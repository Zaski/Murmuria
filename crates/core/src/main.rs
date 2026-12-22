//! Murmuria's core (record 0001): planner, pipeline, model gateway, the HTTP/WS API and the only process that opens
//! the SQLite database. Built in rewrite step 4.

fn main() {
    println!(
        "murmuria-core {} on {:?}: skeleton only",
        env!("CARGO_PKG_VERSION"),
        murmuria_platform::current()
    );
}
