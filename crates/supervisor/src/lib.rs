//! The rules Murmuria's guardian applies, without a window, so they can be tested on every system (records 0001 and
//! 0003): the panic button and the resource guard. The guardian app (`crates/guardian`, Tauri 2) reads the clock and
//! the memory, feeds them in here and carries out what comes back.

pub mod panic;
pub mod resources;

/// A memory reading from the platform layer, in the guard's terms.
pub fn read_memory() -> resources::Memory {
    let (total, available) = murmuria_platform::memory();
    resources::Memory { total, available }
}
