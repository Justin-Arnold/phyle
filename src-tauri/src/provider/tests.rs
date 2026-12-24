//! What every provider must do, checked against the disk and against a
//! remote over a local folder, plus what a remote does when its service
//! lacks an operation.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use async_trait::async_trait;
use bytes::Bytes;
use futures::TryStreamExt;

use super::archive::Archive;
use super::dal::Dal;
use super::disk::Disk;
use super::stage::{self, Point};
use super::*;
use crate::backend::scratch::Scratch;
use crate::model::EntryKind;
use crate::remote::RemoteConfig;

fn remote(scheme: &str, root: Option<&Path>) -> Dal {
    Dal::open(&RemoteConfig {
        id: "test".to_string(),
        name: "Test".to_string(),
        scheme: scheme.to_string(),
        root: root.map(|root| root.to_string_lossy().into_owned()),
        options: HashMap::new(),
    })
    .expect("open the remote")
}

pub(crate) fn run<T>(future: impl std::future::Future<Output = T>) -> T {
    tauri::async_runtime::block_on(future)
}

/// The operations every provider has, with `path` turning a name below the
/// scratch folder `root` into the provider's own path.
pub(crate) fn single_operations(
    provider: &dyn Provider,
    root: &Path,
    path: impl Fn(&str) -> String,
) {
    run(provider.create_new_folder(&path("Folder"))).expect("create a folder");
    if provider.uri(&path("Folder")).starts_with("remote://") {
        run(provider.create_folder(&path("Folder"))).expect("a copy can reuse the folder");
    }
    run(provider.create_file(&path("Folder/a.txt"))).expect("create a file");
    assert!(root.join("Folder/a.txt").is_file());

    for name in ["Folder", "Folder/a.txt"] {
        let item = path(name);
        assert_eq!(
            run(provider.create_file(&item)).unwrap_err().kind,
            ErrorKind::Exists
        );
        assert_eq!(
            run(provider.create_new_folder(&item)).unwrap_err().kind,
            ErrorKind::Exists
        );
    }
    assert!(root.join("Folder/a.txt").is_file());

    let listed: Vec<Entry> = run(async {
        provider
            .list(&path("Folder"))
            .await
            .expect("list the folder")
            .try_concat()
            .await
    })
    .expect("read the listing");
    assert_eq!(listed.len(), 1, "the folder itself isn't listed");
    assert_eq!(listed[0].name, "a.txt");
    assert_eq!(listed[0].kind, EntryKind::File);
    assert_eq!(listed[0].path, provider.uri(&path("Folder/a.txt")));

    let details = run(provider.details(&path("Folder/a.txt"))).expect("read the details");
    assert_eq!(details.kind, EntryKind::File);
    assert_eq!(details.size, Some(0));
    assert_eq!(details.path, provider.uri(&path("Folder/a.txt")));

    run(provider.rename(&path("Folder/a.txt"), &path("Folder/b.txt"))).expect("rename");
    assert!(!root.join("Folder/a.txt").exists());
    assert!(root.join("Folder/b.txt").is_file());

    run(provider.chmod(&path("Folder/b.txt"), 0o640, false)).ok();

    run(provider.delete(&path("Folder"))).expect("delete the folder and what's in it");
    assert!(!root.join("Folder").exists());
}

/// Renaming without replacing, on a provider that says it can: a free name
/// takes a file or a folder, and a taken one, even by an empty folder, is
/// refused with [`ErrorKind::Exists`], leaving both items as they were.
pub(crate) fn renames_only_onto_free_names(
    provider: &dyn Provider,
    root: &Path,
    path: impl Fn(&str) -> String,
) {
    assert!(provider.caps().rename_if_absent);
    fs::create_dir_all(root.join("Stage/inner")).unwrap();
    fs::write(root.join("Stage/inner/a.txt"), b"staged").unwrap();
    fs::write(root.join("file.tmp"), b"new").unwrap();
    fs::write(root.join("taken.txt"), b"old").unwrap();
    fs::create_dir(root.join("Taken")).unwrap();

    run(provider.rename_if_absent(&path("Stage"), &path("Placed")))
        .expect("a folder takes a free name");
    assert_eq!(
        fs::read(root.join("Placed/inner/a.txt")).unwrap(),
        b"staged"
    );
    assert!(!root.join("Stage").exists());

    let refused = run(provider.rename_if_absent(&path("file.tmp"), &path("taken.txt")))
        .expect_err("a file never replaces a file");
    assert_eq!(refused.kind, ErrorKind::Exists);
    assert_eq!(fs::read(root.join("taken.txt")).unwrap(), b"old");
    assert_eq!(fs::read(root.join("file.tmp")).unwrap(), b"new");

    let refused = run(provider.rename_if_absent(&path("Placed"), &path("Taken")))
        .expect_err("a folder never replaces an empty folder");
    assert_eq!(refused.kind, ErrorKind::Exists);
    assert!(root.join("Placed/inner/a.txt").is_file());
    assert_eq!(fs::read_dir(root.join("Taken")).unwrap().count(), 0);

    run(provider.rename_if_absent(&path("file.tmp"), &path("free.txt")))
        .expect("a file takes a free name");
    assert_eq!(fs::read(root.join("free.txt")).unwrap(), b"new");

    for name in ["Placed", "Taken", "taken.txt", "free.txt"] {
        run(provider.delete(&path(name))).expect("tidy up");
    }
}

#[test]
fn a_name_check_sees_files_folders_and_dangling_local_links() {
    let root = Scratch::new("create-probe");
    let remotes = crate::remote::Remotes::default();
    let exists = |name| {
        run(crate::transfer::entry_exists(
            &remotes,
            Scratch::text(&root.join(name)),
        ))
        .unwrap()
    };
    assert!(!exists("New File"));
    fs::write(root.join("New File"), b"keep").unwrap();
    fs::create_dir(root.join("New Folder")).unwrap();
    std::os::unix::fs::symlink("absent", root.join("link")).unwrap();
    for name in ["New File", "New Folder", "link"] {
        assert!(exists(name));
    }
}

#[test]
fn the_disk_does_the_single_operations() {
    let root = Scratch::new("contract-disk");
    let disk = Disk::new(None);

    single_operations(&disk, &root, |name| Scratch::text(&root.join(name)));
}

#[test]
fn a_remote_does_the_single_operations() {
    let root = Scratch::new("contract-remote");
    let dal = remote("fs", Some(&root));

    single_operations(&dal, &root, str::to_string);
}

/// Reading a range, walking a folder, and telling a missing item from a
/// failure, on a remote whose root is the scratch folder `root`.
pub(crate) fn reads_walks_and_lookups(provider: &dyn Provider, root: &Path) {
    fs::create_dir_all(root.join("a/b")).unwrap();
    fs::write(root.join("a/b/file.txt"), b"0123456789").unwrap();

    let reader = run(provider.open_read("a/b/file.txt")).expect("open the file");
    assert_eq!(&run(reader.read(2..5)).unwrap()[..], b"234");

    let mut walked: Vec<String> = run(provider.walk("a"))
        .expect("walk the folder")
        .into_iter()
        .map(|item| item.inner)
        .collect();
    walked.sort();
    assert_eq!(walked, ["a/b", "a/b/file.txt"]);

    assert_eq!(run(provider.lookup("missing")).unwrap(), None);
    let list_error = run(async { provider.list("missing").await?.try_concat().await })
        .expect_err("a missing folder must not look like an empty one");
    assert_eq!(list_error.kind, ErrorKind::Missing);
    fs::create_dir(root.join("empty")).unwrap();
    assert!(
        run(async { provider.list("empty").await?.try_concat().await })
            .expect("an existing empty folder")
            .is_empty()
    );
    let missing = run(provider.stat("missing")).expect_err("nothing is there");
    assert_eq!(missing.kind, ErrorKind::RemoteStatFailed);
    assert_eq!(missing.path, Some(provider.uri("missing")));
}

#[test]
fn a_remote_reads_ranges_walks_and_tells_absent_from_failed() {
    let root = Scratch::new("contract-read");
    let dal = remote("fs", Some(&root));

    reads_walks_and_lookups(&dal, &root);
}

#[test]
fn an_archive_is_read_only_and_names_the_path_as_given() {
    let path = "archive://%2Ftmp%2Fnone.zip!/folder";

    for result in [
        run(Archive.create_folder(path)),
        run(Archive.create_file(path)),
        run(Archive.delete(path)),
        run(Archive.rename(path, "elsewhere")),
        run(Archive.chmod(path, 0o644, false)),
    ] {
        let error = result.expect_err("archives can't change");
        assert_eq!(error.kind, ErrorKind::ReadOnly);
        assert_eq!(error.path.as_deref(), Some(path));
    }
}

/// A remote over a local folder that claims to lack what `caps` leaves out.
struct Masked {
    dal: Dal,
    caps: Caps,
}

#[async_trait]
impl Provider for Masked {
    fn uri(&self, inner: &str) -> String {
        self.dal.uri(inner)
    }
    fn caps(&self) -> Caps {
        self.caps
    }
    async fn list(&self, inner: &str) -> Result<Listing<'_>> {
        self.dal.list(inner).await
    }
    async fn stat(&self, inner: &str) -> Result<Stat> {
        self.dal.stat(inner).await
    }
    async fn lookup(&self, inner: &str) -> Result<Option<Stat>> {
        self.dal.lookup(inner).await
    }
    async fn details(&self, inner: &str) -> Result<EntryDetails> {
        self.dal.details(inner).await
    }
    async fn open_write(&self, inner: &str, if_absent: bool) -> Result<Box<dyn WriteFile>> {
        self.dal.open_write(inner, if_absent).await
    }
    async fn create_folder(&self, inner: &str) -> Result<()> {
        self.dal.create_folder(inner).await
    }
    async fn create_file(&self, inner: &str) -> Result<()> {
        self.dal.create_file(inner).await
    }
    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        self.dal.rename(from, to).await
    }
    async fn delete(&self, inner: &str) -> Result<()> {
        self.dal.delete(inner).await
    }
    async fn remove_file(&self, inner: &str) -> Result<()> {
        self.dal.remove_file(inner).await
    }
}

/// Replaces `target` through a stage, as a transfer does.
async fn replace(provider: &dyn Provider, target: &str, bytes: &'static [u8]) -> Result<()> {
    let mut staged = stage::open(provider, target, true, None).await?;
    if let Err(error) = staged.write(provider, Bytes::from_static(bytes)).await {
        staged.abort(provider).await;
        return Err(error);
    }
    staged
        .finish(provider, bytes.len() as u64, &mut |_: Point| Ok(()))
        .await
}

#[test]
fn a_replace_probes_for_a_free_stage_name_without_exclusive_create() {
    let root = Scratch::new("contract-probe");
    fs::write(root.join("file.txt"), b"original").unwrap();
    let masked = Masked {
        dal: remote("fs", Some(&root)),
        caps: Caps {
            rename: true,
            ..Caps::default()
        },
    };

    run(replace(&masked, "file.txt", b"replacement")).expect("replace through a stage");

    assert_eq!(fs::read(root.join("file.txt")).unwrap(), b"replacement");
    let names: Vec<String> = fs::read_dir(&*root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["file.txt"], "no stage file is left");
}

#[test]
fn a_memory_remote_without_rename_refuses_to_replace_but_writes_new_files() {
    let memory = remote("memory", None);
    assert!(!memory.caps().rename);

    run(async {
        let mut staged = stage::open(&memory, "new.txt", false, None).await?;
        staged.write(&memory, Bytes::from_static(b"data")).await?;
        staged.finish(&memory, 4, &mut |_: Point| Ok(())).await
    })
    .expect("write a new file");
    assert_eq!(run(memory.stat("new.txt")).unwrap().size, 4);

    let error = match run(stage::open(&memory, "new.txt", true, None)) {
        Ok(_) => panic!("a replace needs a rename"),
        Err(error) => error,
    };
    assert_eq!(error.kind, ErrorKind::Unsupported);
    assert_eq!(run(memory.stat("new.txt")).unwrap().size, 4);
}

#[test]
fn the_disk_hands_over_a_big_folder_in_batches() {
    let root = Scratch::new("contract-disk-batches");
    for number in 0..600 {
        fs::write(root.join(format!("{number}.txt")), "").expect("write a file");
    }
    let disk = Disk::new(None);
    let sizes: Vec<usize> = run(async {
        disk.list(&root.to_string_lossy())
            .await
            .expect("list the folder")
            .map_ok(|batch| batch.len())
            .try_collect()
            .await
    })
    .expect("read the listing");
    assert_eq!(sizes, [256, 256, 88]);
}
