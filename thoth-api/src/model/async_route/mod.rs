//! THOTH-ASYNC-01 Release R, slice R2 (routes, detector, controls, Property P; thoth#1141
//! sections 4.4 to 4.7, 6, 7 and 8). The state machines live in the database (migration
//! `20261215_release_r_events`); this module holds the staff commands, the detector loop and the
//! tests that run them against the real schema.
pub mod commands;
pub mod detector;
#[cfg(test)]
mod tests;
