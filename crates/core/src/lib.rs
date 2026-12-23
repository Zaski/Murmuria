//! Murmuria's core (record 0001): planner, pipeline, model gateway, the HTTP/WS API and the only process that opens
//! the database. So far: the database, usage caps and projects.

pub mod api;
pub mod caps;
pub mod claude;
pub mod db;
pub mod deps;
pub mod detect;
pub mod instance;
pub mod lead;
pub mod pipeline;
pub mod settings;
pub mod steps;
pub mod usage;
pub mod work;
