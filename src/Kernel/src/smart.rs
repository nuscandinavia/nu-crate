pub(crate) mod library;
mod rule;
mod store;
#[cfg(test)]
mod tests;

pub(crate) use library::{fold, split};
pub use library::{days, Library, Matcher};
pub use rule::Rule;
