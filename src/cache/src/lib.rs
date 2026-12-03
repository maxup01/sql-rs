mod error;
mod frame;
mod page_replacer;
mod pool;

pub use error::{CacheError, Result};
pub use pool::{BufferPool, PageChanged, Pool};
