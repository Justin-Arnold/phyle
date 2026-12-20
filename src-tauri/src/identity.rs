//! The local disk build must never open or migrate the regular profile.
//! Decide at build time, before even the database recovery CLI starts.
pub const DISK: bool = option_env!("PHYLE_DISK").is_some();

pub const APP_ID: &str = if DISK {
    "xyz.lab118.phyle.disk"
} else {
    "xyz.lab118.phyle"
};

pub const TEMP_ROOT: &str = if DISK { "phyle-disk" } else { "phyle" };
pub const KEYRING: &str = if DISK {
    "xyz.lab118.phyle.disk.connections.v1"
} else {
    "xyz.lab118.phyle.connections.v1"
};
