//! Notes data and transactions. No dependency on download readiness or GUI lifetime.
pub mod model;
pub mod store;
pub mod export;
pub mod lifecycle;
pub type Result<T> = std::result::Result<T, String>;
