//! THOTH-ASYNC-01 Release R, slice R1 (events and emission, thoth#1141 sections 4 and 5).
//!
//! The emission itself lives in the database (`async_work_emit` and the event-table triggers of
//! migration `20261215_release_r_events`); this module holds the tests that run it against the
//! real schema.
pub mod commands;
#[cfg(test)]
mod rows;
#[cfg(test)]
mod rows17;
#[cfg(test)]
pub(crate) mod tests;
