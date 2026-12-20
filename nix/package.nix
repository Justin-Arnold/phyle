{
  lib,
  rustPlatform,
  importNpmLock,
  cargo-tauri,
  nodejs_22,
  pkg-config,
  wrapGAppsHook3,
  webkitgtk_4_1,
  libsoup_3,
  glib-networking,
  gst_all_1,
  sqlite,
  zstd,
  cacert,
  samba,
  uid_wrapper,
  nss_wrapper,
  librsvg,
  ffmpeg-headless,
  disk ? false,
}:

let
  root = ../.;

  # The SMB provider's tests run a Samba server of their own, as the test's
  # own user under uid_wrapper and nss_wrapper. The dev shell sets these too.
  smbTests = {
    PHYLE_TEST_SAMBA = "${samba}";
    PHYLE_TEST_UID_WRAPPER = "${uid_wrapper}/lib/libuid_wrapper.so";
    PHYLE_TEST_NSS_WRAPPER = "${nss_wrapper}/lib/libnss_wrapper.so";
  };
in
rustPlatform.buildRustPackage (finalAttrs: {
  pname = if disk then "phyle-disk" else "phyle";
  version = (lib.importJSON ../package.json).version;

  src = lib.fileset.toSource {
    inherit root;
    fileset = lib.fileset.unions [
      ../LICENSE
      ../NOTICE
      ../package.json
      ../package-lock.json
      ../vite.config.js
      ../scripts
      # Roadmap-only changes should not rebuild the desktop app.
      (lib.fileset.fileFilter (file: !(lib.hasSuffix ".draft.json" file.name)) ../changelog)
      ../site/site.config.mjs
      ../src-tauri
      # The interface: the build makes its page, and a Rust test compares its
      # checked-in bindings with the backend.
      ../ui
    ];
  };

  cargoRoot = "src-tauri";
  buildAndTestSubdir = finalAttrs.cargoRoot;
  cargoLock.lockFile = ../src-tauri/Cargo.lock;

  # node_modules straight from package-lock.json, so there's no hash to keep.
  npmDeps = importNpmLock { npmRoot = root; };

  nativeBuildInputs = [
    cargo-tauri.hook
    nodejs_22
    importNpmLock.npmConfigHook
    pkg-config
    wrapGAppsHook3
  ];

  buildInputs = [
    webkitgtk_4_1
    libsoup_3
    glib-networking
    gst_all_1.gst-plugins-base
    gst_all_1.gst-plugins-good
    # WebKitGTK plays audio and video through GStreamer. H.264 and AAC, the
    # codecs most videos use, come from gst-libav; bad and ugly hold the rest
    # of the common formats and containers.
    gst_all_1.gst-plugins-bad
    gst_all_1.gst-plugins-ugly
    gst_all_1.gst-libav
    # nixpkgs' Rust hooks link these from the system instead of the copies
    # the crates bundle.
    sqlite
    zstd
  ];

  # Only the library's unit tests; the binary needs a display.
  cargoTestFlags = [ "--lib" ];

  # Give the local build its own desktop identity without changing XDG_DATA_HOME.
  preBuild = lib.optionalString disk ''
    export PHYLE_DISK=1
    export PHYLE_FFMPEG=${lib.getExe' ffmpeg-headless "ffmpeg"}
    substituteInPlace src-tauri/tauri.conf.json \
      --replace-fail '"xyz.lab118.phyle"' '"xyz.lab118.phyle.disk"' \
      --replace-fail '"Phyle"' '"Phyle Disk"'
    substituteInPlace ui/index.html --replace-fail '<title>Phyle</title>' '<title>Phyle Disk</title>'
    for size in 32 64 128 256 512; do
      case "$size" in
        512) name=icon ;;
        256) name=128x128@2x ;;
        *) name="''${size}x$size" ;;
      esac
      ${lib.getExe' librsvg "rsvg-convert"} -w "$size" -h "$size" src-tauri/icons/disk.svg > "src-tauri/icons/$name.png"
    done
  '';

  postInstall =
    if disk then
      ''
        mv "$out/bin/phyle" "$out/bin/phyle-disk"
        mkdir -p "$out/share/phyle-disk"
        touch "$out/share/phyle-disk/activity-v1"
        # Only the normal application can register for opening folders.
        unlink "$out/share/dbus-1/services/org.freedesktop.FileManager1.service"
        unlink "$out/share/metainfo/xyz.lab118.phyle.metainfo.xml"
        mv "$out/share/applications/Phyle Disk.desktop" "$out/share/applications/xyz.lab118.phyle.disk.desktop"
        substituteInPlace "$out/share/applications/xyz.lab118.phyle.disk.desktop" \
          --replace-fail 'Exec=phyle %U' "Exec=$out/bin/phyle-disk" \
          --replace-fail 'StartupWMClass=phyle' 'StartupWMClass=phyle-disk' \
          --replace-fail 'Icon=phyle' "Icon=$out/share/icons/phyle-disk.svg" \
          --replace-fail 'MimeType=inode/directory;' ""
        install -Dm644 src-tauri/icons/disk.svg "$out/share/icons/phyle-disk.svg"
        for icon in "$out"/share/icons/hicolor/*/apps/phyle.png; do
          mv "$icon" "$(dirname "$icon")/phyle-disk.png"
        done
      ''
    else
      ''
        substituteInPlace $out/share/dbus-1/services/org.freedesktop.FileManager1.service \
          --replace-fail /usr/bin/phyle $out/bin/phyle
      '';
  # The HTTP client loads the system's CA certificates when it's built, and
  # the build sandbox has none.
  preCheck = ''
    export SSL_CERT_FILE=${cacert}/etc/ssl/certs/ca-bundle.crt
  ''
  + lib.concatStrings (lib.mapAttrsToList (name: value: "export ${name}=${value}\n") smbTests);

  passthru = { inherit smbTests; };

  meta = {
    description = "A dual-pane file manager for Linux";
    homepage = "https://github.com/Justin-Arnold/phyle";
    license = lib.licenses.gpl3Only;
    mainProgram = finalAttrs.pname;
    platforms = lib.platforms.linux;
  };
})
