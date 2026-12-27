//! Murmuria's core (record 0001): planner, pipeline, model gateway, the HTTP/WS API and the only process that opens
//! the database. So far: the database, usage caps and projects.

pub mod api;
pub mod board;
pub mod caps;
pub mod checks;
pub mod claude;
pub mod db;
pub mod departments;
pub mod deps;
pub mod detect;
pub mod direction;
pub mod drafts;
pub mod envelope;
pub mod formation;
pub mod health;
pub mod instance;
pub mod integrate;
pub mod keys;
pub mod lead;
pub mod memory;
pub mod money;
pub mod ollama;
pub mod openai;
pub mod orders;
pub mod pipeline;
pub mod providers;
pub mod requests;
pub mod resets;
pub mod runner;
pub mod settings;
pub mod steps;
pub mod usage;
pub mod vigia;
pub mod vigia_judge;
pub mod visto;
pub mod work;
