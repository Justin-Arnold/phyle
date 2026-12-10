//! A Samba server for the SMB tests: `smbd` and `samba-dcerpcd` from nixpkgs
//! on a free loopback port, with their own configuration, users and shares
//! in a scratch folder. They run as the test's own user under `uid_wrapper`
//! and `nss_wrapper`, as Samba's own test suite runs them, so nothing reads
//! or changes the system's users or its `smb.conf`.
//!
//! The dev shell and the Nix build say where Samba and the wrappers are, in
//! `PHYLE_TEST_SAMBA`, `PHYLE_TEST_UID_WRAPPER` and `PHYLE_TEST_NSS_WRAPPER`.
//! Without them, as in a plain `cargo test`, the SMB tests say so and pass
//! without running; the Nix build always runs them.
//!
//! Each server's daemons share a process group, which is killed when the
//! server is dropped, when the test process exits, and, through
//! `PR_SET_PDEATHSIG`, when it dies. Its folder goes with it, except when
//! the process dies.

use std::fs;
use std::io;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const USER: &str = "tester";
pub const PASSWORD: &str = "hunter2";

/// The shares a listing shows: two only the user can use, and one anyone can.
pub const SHARES: [&str; 3] = ["one", "public", "two"];

/// A share listings leave out.
pub const HIDDEN: &str = "hidden$";

/// How long a server may take to start.
const START_LIMIT: Duration = Duration::from_secs(30);

/// Where Samba and the wrappers are.
#[derive(Clone)]
struct Samba {
    smbd: PathBuf,
    dcerpcd: PathBuf,
    smbpasswd: PathBuf,
    smbstatus: PathBuf,
    preload: String,
}

fn samba() -> Option<Samba> {
    let root = PathBuf::from(std::env::var_os("PHYLE_TEST_SAMBA")?);
    let uid = std::env::var("PHYLE_TEST_UID_WRAPPER").ok()?;
    let nss = std::env::var("PHYLE_TEST_NSS_WRAPPER").ok()?;
    Some(Samba {
        smbd: root.join("bin/smbd"),
        dcerpcd: root.join("libexec/samba/samba-dcerpcd"),
        smbpasswd: root.join("bin/smbpasswd"),
        smbstatus: root.join("bin/smbstatus"),
        preload: format!("{uid}:{nss}"),
    })
}

/// Says once that the SMB tests aren't running.
fn skipped() {
    static SAID: OnceLock<()> = OnceLock::new();
    SAID.get_or_init(|| {
        eprintln!(
            "SMB tests skipped: PHYLE_TEST_SAMBA isn't set. Run them in `nix develop` or `nix build`."
        );
    });
}

pub struct Server {
    samba: Samba,
    dir: Folder,
    pub port: u16,
    /// The daemons' process group.
    group: i32,
    /// `smbd`, then `samba-dcerpcd`.
    daemons: Vec<Child>,
}

impl Server {
    /// Starts a server of its own, for a test that counts or drops
    /// connections; `None` when Samba isn't there to run.
    pub fn start() -> Option<Self> {
        Self::try_start().unwrap_or_else(|error| panic!("{error}"))
    }

    fn try_start() -> Result<Option<Self>, String> {
        let Some(samba) = samba() else {
            skipped();
            return Ok(None);
        };
        // A port picked this way can be taken before smbd binds it, so a
        // start that fails is tried again on another.
        let mut failures = Vec::new();
        for _ in 0..3 {
            match Self::start_with(&samba) {
                Ok(server) => return Ok(Some(server)),
                Err(error) => failures.push(error),
            }
        }
        Err(format!(
            "the test Samba server didn't start:\n{}",
            failures.join("\n---\n")
        ))
    }

    /// The server every test without needs of its own uses. Tests keep to a
    /// folder of their own on it ([`Server::folder`]).
    pub fn shared() -> Option<&'static Self> {
        // A server that didn't start is remembered, so each test that wants
        // it fails at once rather than trying again.
        static SHARED: OnceLock<Result<Option<Server>, String>> = OnceLock::new();
        let shared = SHARED.get_or_init(|| {
            let server = Self::try_start()?;
            if let Some(server) = &server {
                SHARED_GROUP.store(server.group, Ordering::SeqCst);
                let _ = SHARED_DIR.set(server.dir.to_path_buf());
                // SAFETY: registers a plain function with no state.
                unsafe { libc::atexit(kill_shared) };
            }
            Ok(server)
        });
        match shared {
            Ok(server) => server.as_ref(),
            Err(error) => panic!("{error}"),
        }
    }

    fn start_with(samba: &Samba) -> Result<Self, String> {
        let dir = Folder::new()?;
        for sub in [
            "private", "lock", "state", "cache", "pid", "ncalrpc", "log", "one", "two", "public",
            "hidden",
        ] {
            fs::create_dir_all(dir.join(sub)).map_err(|error| error.to_string())?;
        }
        let port = free_port();
        write_config(&dir, port).map_err(|error| error.to_string())?;

        let environment = |command: &mut Command| {
            wrapped(command, samba, &dir);
        };

        let mut add_user = Command::new(&samba.smbpasswd);
        environment(&mut add_user);
        let mut add_user = add_user
            .arg("-c")
            .arg(dir.join("smb.conf"))
            .args(["-s", "-a", USER])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("smbpasswd: {error}"))?;
        {
            use std::io::Write;
            let mut stdin = add_user.stdin.take().expect("smbpasswd's input");
            writeln!(stdin, "{PASSWORD}\n{PASSWORD}").map_err(|error| error.to_string())?;
        }
        let added = add_user
            .wait_with_output()
            .map_err(|error| error.to_string())?;
        if !added.status.success() {
            return Err(format!(
                "smbpasswd failed: {}",
                String::from_utf8_lossy(&added.stderr)
            ));
        }

        let output = |name: &str| -> Result<Stdio, String> {
            fs::File::create(dir.join(name))
                .map(Stdio::from)
                .map_err(|error| error.to_string())
        };
        let mut smbd = Command::new(&samba.smbd);
        environment(&mut smbd);
        smbd.arg("-s")
            .arg(dir.join("smb.conf"))
            .args(["-F", "--no-process-group", "--debug-stdout", "-d", "1"])
            .stdout(output("smbd.out")?)
            .stderr(output("smbd.err")?)
            .process_group(0);
        let smbd = spawn(smbd).map_err(|error| format!("smbd: {error}"))?;
        let group = smbd.id() as i32;
        let mut daemons = vec![smbd];

        let mut dcerpcd = Command::new(&samba.dcerpcd);
        environment(&mut dcerpcd);
        dcerpcd
            .arg("-s")
            .arg(dir.join("smb.conf"))
            .args(["--libexec-rpcds", "--np-only", "-l"])
            .arg(dir.join("log"))
            .args(["-F", "--no-process-group", "--debug-stdout", "-d", "1"])
            .stdout(output("dcerpcd.out")?)
            .stderr(output("dcerpcd.err")?)
            .process_group(group);
        match spawn(dcerpcd) {
            Ok(child) => daemons.push(child),
            Err(error) => {
                kill_group(group);
                return Err(format!("samba-dcerpcd: {error}"));
            }
        }

        let mut server = Self {
            samba: samba.clone(),
            dir,
            port,
            group,
            daemons,
        };
        let started = Instant::now();
        let address = SocketAddr::from(([127, 0, 0, 1], port));
        loop {
            let listening =
                TcpStream::connect_timeout(&address, Duration::from_millis(200)).is_ok();
            // smbd asks samba-dcerpcd for the share list through this socket.
            let serving = server.dir.join("ncalrpc/np/srvsvc").exists();
            if listening && serving {
                return Ok(server);
            }
            let stopped = server
                .daemons
                .iter_mut()
                .any(|daemon| !matches!(daemon.try_wait(), Ok(None)));
            if stopped || started.elapsed() > START_LIMIT {
                return Err(server.logs());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// The daemons' output, for a server that didn't start.
    fn logs(&self) -> String {
        ["smbd.out", "smbd.err", "dcerpcd.out", "dcerpcd.err"]
            .iter()
            .map(|name| {
                let text = fs::read_to_string(self.dir.join(name)).unwrap_or_default();
                let tail: Vec<&str> = text.lines().rev().take(15).collect();
                format!(
                    "{name}:\n{}",
                    tail.into_iter().rev().collect::<Vec<_>>().join("\n")
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// `host:port` for the remote's endpoint.
    pub fn address(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    /// Where the share `share` is on disk.
    pub fn share(&self, share: &str) -> PathBuf {
        let folder = if share == HIDDEN { "hidden" } else { share };
        self.dir.join(folder)
    }

    /// A new, empty folder of the test's own in `share`, by its name there.
    pub fn folder(&self, share: &str, label: &str) -> String {
        let name = format!("{label}-{}", crate::paths::nonce(8));
        fs::create_dir_all(self.share(share).join(&name)).unwrap();
        name
    }

    /// How many files and folders clients have open on the server.
    pub fn open_files(&self) -> usize {
        let mut status = Command::new(&self.samba.smbstatus);
        wrapped(&mut status, &self.samba, &self.dir);
        let output = status
            .arg("-s")
            .arg(self.dir.join("smb.conf"))
            .arg("-L")
            .stderr(Stdio::null())
            .output()
            .expect("run smbstatus");
        // Each open file is a line that starts with the pid holding it.
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter(|line| line.trim_start().starts_with(|c: char| c.is_ascii_digit()))
            .count()
    }

    /// How many connections the test process has open to this server.
    pub fn connections(&self) -> usize {
        let table = fs::read_to_string("/proc/net/tcp").unwrap_or_default();
        let port = format!("{:04X}", self.port);
        table
            .lines()
            .skip(1)
            .filter(|line| {
                let fields: Vec<&str> = line.split_whitespace().collect();
                // The remote address, and 01 for an established connection.
                fields.len() > 3
                    && fields[2].rsplit(':').next() == Some(port.as_str())
                    && fields[3] == "01"
            })
            .count()
    }

    /// Ends every client connection from the server's side, as a server
    /// restarting or a network dropping would.
    pub fn drop_connections(&self) {
        for pid in children(self.daemons[0].id() as i32) {
            let name = fs::read_to_string(format!("/proc/{pid}/cmdline")).unwrap_or_default();
            if name.contains("notifyd") || name.contains("cleanupd") || name.contains("scavenger") {
                continue;
            }
            // SAFETY: a signal to a process this server started.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        kill_group(self.group);
        for daemon in &mut self.daemons {
            let _ = daemon.wait();
        }
    }
}

/// The server's folder, removed with everything in it when it's dropped.
///
/// It's kept short: Samba makes sockets inside it, whose paths can't be
/// longer than 107 bytes, so a long temp folder gives way to `/tmp`.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Result<Self, String> {
        let temp = std::env::temp_dir();
        let base = if temp.as_os_str().len() <= 48 || !Path::new("/tmp").is_dir() {
            temp
        } else {
            PathBuf::from("/tmp")
        };
        let path = base.join(format!("phyle-smbd-{}", crate::paths::nonce(8)));
        fs::create_dir_all(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        Ok(Self(path))
    }
}

impl std::ops::Deref for Folder {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// `command` as a Samba program run under the wrappers, with `dir`'s users.
fn wrapped<'a>(command: &'a mut Command, samba: &Samba, dir: &Path) -> &'a mut Command {
    command
        .env("LD_PRELOAD", &samba.preload)
        .env("UID_WRAPPER", "1")
        .env("UID_WRAPPER_ROOT", "1")
        .env("NSS_WRAPPER_PASSWD", dir.join("passwd"))
        .env("NSS_WRAPPER_GROUP", dir.join("group"))
        .stdin(Stdio::null())
}

/// The shared server's process group and folder, for [`kill_shared`]: it
/// lives in a static, so it's never dropped.
static SHARED_GROUP: AtomicI32 = AtomicI32::new(0);
static SHARED_DIR: OnceLock<PathBuf> = OnceLock::new();

extern "C" fn kill_shared() {
    let group = SHARED_GROUP.load(Ordering::SeqCst);
    if group > 0 {
        kill_group(group);
    }
    if let Some(dir) = SHARED_DIR.get() {
        let _ = fs::remove_dir_all(dir);
    }
}

fn kill_group(group: i32) {
    // SAFETY: a signal to a process group this harness made.
    unsafe { libc::killpg(group, libc::SIGKILL) };
}

/// The processes whose parent is `parent`.
fn children(parent: i32) -> Vec<i32> {
    let Ok(entries) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<i32>().ok())
        .filter(|pid| {
            fs::read_to_string(format!("/proc/{pid}/stat"))
                .ok()
                .and_then(|stat| {
                    // The fields after the name, which is in parentheses.
                    let rest = stat.rsplit_once(')')?.1;
                    rest.split_whitespace().nth(1)?.parse::<i32>().ok()
                })
                == Some(parent)
        })
        .collect()
}

fn free_port() -> u16 {
    TcpListener::bind(("127.0.0.1", 0))
        .and_then(|listener| listener.local_addr())
        .map(|address| address.port())
        .expect("a free port")
}

/// Starts `command` from a thread that lasts as long as the test process, so
/// `PR_SET_PDEATHSIG` ends the daemons only when the process does.
fn spawn(mut command: Command) -> io::Result<Child> {
    type Request = (Command, mpsc::Sender<io::Result<Child>>);
    static SPAWNER: OnceLock<Mutex<mpsc::Sender<Request>>> = OnceLock::new();
    let spawner = SPAWNER.get_or_init(|| {
        let (send, receive) = mpsc::channel::<Request>();
        std::thread::spawn(move || {
            for (mut command, reply) in receive {
                let _ = reply.send(command.spawn());
            }
        });
        Mutex::new(send)
    });
    // SAFETY: prctl is async-signal-safe, as pre_exec requires.
    unsafe {
        command.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            Ok(())
        });
    }
    let (reply, answer) = mpsc::channel();
    spawner
        .lock()
        .unwrap()
        .send((command, reply))
        .map_err(|_| io::Error::other("the spawner thread is gone"))?;
    answer
        .recv()
        .map_err(|_| io::Error::other("the spawner thread is gone"))?
}

fn write_config(dir: &Path, port: u16) -> io::Result<()> {
    // SAFETY: getuid and getgid can't fail.
    let (uid, gid) = unsafe { (libc::getuid(), libc::getgid()) };
    let home = dir.display();
    fs::write(
        dir.join("passwd"),
        format!(
            "root:x:0:0:root:{home}:/bin/false\n\
             {USER}:x:{uid}:{gid}:{USER}:{home}:/bin/false\n\
             nobody:x:65534:65534:nobody:{home}:/bin/false\n"
        ),
    )?;
    fs::write(
        dir.join("group"),
        format!("root:x:0:\n{USER}:x:{gid}:\nnogroup:x:65534:\n"),
    )?;

    let at = |name: &str| dir.join(name).display().to_string();
    let config = format!(
        "[global]
  netbios name = PHYLETEST
  workgroup = WORKGROUP
  server role = standalone server
  smb ports = {port}
  interfaces = 127.0.0.1
  bind interfaces only = yes
  private dir = {private}
  binddns dir = {private}
  lock directory = {lock}
  state directory = {state}
  cache directory = {cache}
  pid directory = {pid}
  ncalrpc dir = {ncalrpc}
  log file = {log}/%m.log
  log level = 1
  passdb backend = tdbsam:{private}/passdb.tdb
  load printers = no
  printing = bsd
  printcap name = /dev/null
  disable spoolss = yes
  map to guest = Bad User
  guest account = nobody
  rpc start on demand helpers = no
[one]
  path = {one}
  read only = no
  valid users = {USER}
[two]
  path = {two}
  read only = no
  valid users = {USER}
[public]
  path = {public}
  read only = no
  guest ok = yes
  force user = {USER}
[hidden$]
  path = {hidden}
  read only = no
  valid users = {USER}
",
        private = at("private"),
        lock = at("lock"),
        state = at("state"),
        cache = at("cache"),
        pid = at("pid"),
        ncalrpc = at("ncalrpc"),
        log = at("log"),
        one = at("one"),
        two = at("two"),
        public = at("public"),
        hidden = at("hidden"),
    );
    fs::write(dir.join("smb.conf"), config)
}
