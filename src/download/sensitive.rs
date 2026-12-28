//! In-memory process input. Never format its contents.
#[derive(Default)]
pub(crate) struct SensitiveBytes(pub(crate) Vec<u8>);
impl std::fmt::Debug for SensitiveBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<sensitive>")
    }
}
impl Drop for SensitiveBytes {
    fn drop(&mut self) {
        self.0.fill(0);
    }
}
