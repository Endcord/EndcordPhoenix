#[path = "../src/pets/limits.rs"]
mod limits;

use limits::{FRAME_NAMES, MAX_PETS, Slots, Spec, parse};
use serde_json::{Value, json};
use std::sync::mpsc::sync_channel;
use std::time::{Duration, Instant};

fn pixel() -> Value {
    let frames: serde_json::Map<String, Value> = FRAME_NAMES.iter().map(|name| (name.to_string(), json!(vec!["x..............."; 16]))).collect();
    json!({
        "kind": "pixel", "id": "test-pet", "palette": {"x": "#010203"},
        "frames": frames, "follows": ["oneko"], "speed": 9, "sleepAfter": 50
    })
}

#[test]
fn pet_spec_rejects_unbounded_or_ambiguous_values() {
    let good = pixel();
    let Some(Spec::Pixel { id, palette, frames, follows, speed, sleep_after }) = parse(&good.to_string()) else { panic!("valid pixel refused") };
    assert_eq!(id, "test-pet");
    assert_eq!(palette.len(), 1);
    assert_eq!(frames.len(), 5);
    assert_eq!(follows, ["oneko"]);
    assert_eq!(speed, 9.0);
    assert_eq!(sleep_after, 50);

    for (field, value) in [
        ("id", json!("x".repeat(65))),
        ("id", json!("private\ntext")),
        ("palette", json!({"xx":"#010203"})),
        ("palette", json!({"x":"+00123"})),
        ("follows", json!(vec!["oneko"; 9])),
        ("sleepAfter", json!(u32::MAX)),
        ("frames", json!({})),
    ] {
        let mut bad = good.clone();
        bad[field] = value;
        assert!(parse(&bad.to_string()).is_none(), "{field} must be bounded");
    }
    let mut bad = good.clone();
    bad["frames"]["run1"][0] = json!("x".repeat(17));
    assert!(parse(&bad.to_string()).is_none());
    bad = good.clone();
    bad["frames"]["sit"] = json!(vec!["."; 17]);
    assert!(parse(&bad.to_string()).is_none());
    assert!(parse(&format!("{{\"kind\":\"oneko\",\"padding\":\"{}\"}}", "x".repeat(16 * 1024))).is_none());
    assert!(parse(r#"{"kind":"private unknown tag"}"#).is_none());
}

#[test]
fn registration_cap_and_full_queue_never_prevent_removal() {
    let (sender, receiver) = sync_channel(MAX_PETS);
    let mut slots = Slots::default();
    let now = Instant::now();
    let mut numbers = Vec::new();
    for _ in 0..MAX_PETS {
        numbers.push(slots.enqueue(&sender, Spec::Oneko {}, now).unwrap());
    }
    assert!(slots.enqueue(&sender, Spec::Oneko {}, now).is_none());
    for id in numbers {
        slots.release(id);
        assert!(!slots.contains(id));
    }
    // The renderer has not consumed the old adds, but retiring their handles is immediate.
    assert!(slots.enqueue(&sender, Spec::Oneko {}, now).is_none(), "full queue is nonblocking");
    for pending in receiver.try_iter() {
        assert!(matches!(pending.spec, Spec::Oneko {}));
        assert!(!slots.contains(pending.number));
    }
    let id = slots.enqueue(&sender, Spec::Oneko {}, now).unwrap();
    assert!(slots.contains(id));
    assert_eq!(receiver.try_recv().unwrap().number, id);
    slots.release(id);
    slots.release(id);
    assert!(!slots.contains(id));

    while let Some(number) = slots.enqueue(&sender, Spec::Oneko {}, now) {
        slots.release(number);
        assert!(receiver.try_recv().is_ok());
    }
    assert!(slots.enqueue(&sender, Spec::Oneko {}, now).is_none(), "registration rate cap");
    assert!(slots.enqueue(&sender, Spec::Oneko {}, now + Duration::from_secs(1)).is_some());
}

#[test]
fn shipped_pets_pass_the_validator_and_stop_removes_every_registration() {
    let host = endcord_runtime::StandIn::new();
    let mut engine = endcord_runtime::Engine::new(host.clone(), endcord_runtime::Options::default()).unwrap();
    engine.load("oneko", include_str!("../../../plugins/oneko.js")).unwrap();
    engine.start("oneko").unwrap();
    engine.set_setting("oneko", "cat", "true").unwrap();
    engine.set_setting("oneko", "puppy", "true").unwrap();
    let specs = host.pets();
    assert_eq!(specs.len(), 3);
    for (_, spec) in specs {
        assert!(parse(&spec).is_some());
    }
    engine.stop("oneko").unwrap();
    assert!(host.pets().is_empty());
}
