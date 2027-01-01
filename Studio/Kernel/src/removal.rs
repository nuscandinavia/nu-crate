mod disk;
mod store;
#[cfg(test)]
mod tests;

pub(crate) use store::{Cut, Gone, FILE, PART};
#[cfg(test)]
pub(crate) use store::Removals;
