//! How long loading and starting every built-in plugin takes, as the loader does at Discord's start.
//! `cargo run --release -p endcord-loader --example startup_cost`

use std::time::Instant;

use endcord_common::BUILTIN;
use endcord_runtime::{Engine, Options, StandIn};

fn main() {
    let mut engine = Engine::new(StandIn::new(), Options::default()).unwrap();
    let started = Instant::now();
    for builtin in BUILTIN {
        engine.load(builtin.id, builtin.source).unwrap();
    }
    let loaded = started.elapsed();
    let mut slowest = Vec::new();
    for builtin in BUILTIN {
        let at = Instant::now();
        engine.start(builtin.id).unwrap();
        slowest.push((at.elapsed(), builtin.id));
    }
    slowest.sort();
    slowest.reverse();
    println!("{} plugins: load {loaded:?}, load and start {:?}", BUILTIN.len(), started.elapsed());
    for (time, id) in slowest.iter().take(5) {
        println!("  start {id}: {time:?}");
    }
}
