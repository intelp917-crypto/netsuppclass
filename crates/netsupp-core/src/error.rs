//! Error types for the core crate.

use thiserror::Error;

pub type Result<T> = std::result::Result<T, CoreError>;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("شناسه نامعتبر است: {0}")]
    InvalidId(String),

    #[error("خطای مولد اعداد تصادفی: {0}")]
    Random(String),

    #[error("خطای ورودی/خروجی: {0}")]
    Io(#[from] std::io::Error),

    #[error("خطای قالب‌بندی داده: {0}")]
    Serde(#[from] serde_json::Error),

    #[error("پیکربندی نامعتبر است: {0}")]
    Config(String),

    #[error("تاریخ میلادی نامعتبر است: {0}")]
    InvalidDate(String),
}
