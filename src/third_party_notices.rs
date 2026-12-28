//! Current executable's offline notices. No installation-directory or network lookup.
#[cfg(windows)]
pub static TEXT: &str = include_str!(concat!(env!("OUT_DIR"), "/windows_bundled_notices.txt"));
#[cfg(not(windows))]
pub static TEXT: &str = include_str!(concat!(env!("OUT_DIR"), "/third_party_notices.txt"));
