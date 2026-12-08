use futures_executor::block_on;
use futures_util::future::join_all;
use serde_json::{json, Value};

use super::CounterInstance;

fn ask(counter: &CounterInstance, body: Value) -> (u16, Value) {
    block_on(counter.fetch(body.to_string().as_bytes()))
}

#[test]
fn the_first_claim_wins_the_second_is_told_so_and_a_release_reopens_it() {
    let counter = CounterInstance::default();
    assert_eq!(
        ask(&counter, json!({"op": "claim", "key": "event:evt_1"})).1,
        json!({"claimed": true})
    );
    assert_eq!(
        ask(&counter, json!({"op": "claim", "key": "event:evt_1"})).1,
        json!({"claimed": false})
    );
    assert_eq!(
        ask(&counter, json!({"op": "claim", "key": "event:evt_2"})).1,
        json!({"claimed": true})
    );
    assert_eq!(
        ask(&counter, json!({"op": "release", "key": "event:evt_1"})).1,
        json!({"released": true})
    );
    assert_eq!(
        ask(&counter, json!({"op": "claim", "key": "event:evt_1"})).1,
        json!({"claimed": true})
    );
}

#[test]
fn claims_at_once_resolve_to_one_winner() {
    let counter = CounterInstance::default();
    let body = json!({"op": "claim", "key": "event:evt_9"}).to_string();
    let answers = block_on(join_all((0..6).map(|_| counter.fetch(body.as_bytes()))));
    let winners = answers
        .iter()
        .filter(|(_, answer)| answer["claimed"] == true)
        .count();
    assert_eq!(winners, 1);
}

#[test]
fn a_claim_needs_a_key() {
    let counter = CounterInstance::default();
    assert_eq!(ask(&counter, json!({"op": "claim"})).0, 400);
    assert_eq!(ask(&counter, json!({"op": "claim", "key": null})).0, 400);
    assert_eq!(ask(&counter, json!({"op": "release"})).0, 400);
}

#[test]
fn an_unknown_op_a_retired_op_and_a_bad_body_are_refused() {
    let counter = CounterInstance::default();
    for body in [
        json!({"op": "drop_everything"}),
        json!({"op": "allocate", "seats": 5}),
        json!({"op": "at_least", "count": 5}),
        json!({"op": "read"}),
    ] {
        assert_eq!(ask(&counter, body).0, 400);
    }
    let (status, answer) = block_on(counter.fetch(b"not json"));
    assert_eq!(
        (status, answer),
        (400, json!({"error": "expected a JSON body"}))
    );
    assert_eq!(
        ask(&counter, json!({})).1,
        json!({"error": "unknown op undefined"})
    );
}

#[test]
fn one_bad_call_does_not_wedge_the_object_for_the_next_one() {
    let counter = CounterInstance::default();
    ask(&counter, json!({"op": "nonsense"}));
    assert_eq!(
        ask(&counter, json!({"op": "claim", "key": "event:evt_3"})).1,
        json!({"claimed": true})
    );
}

#[test]
fn a_claim_is_stored_as_the_number_one_so_existing_objects_still_read() {
    let counter = CounterInstance::default();
    counter
        .storage
        .map
        .borrow_mut()
        .insert("claim:event:old".into(), json!(1));
    assert_eq!(
        ask(&counter, json!({"op": "claim", "key": "event:old"})).1,
        json!({"claimed": false})
    );
    ask(&counter, json!({"op": "claim", "key": "event:new"}));
    assert_eq!(
        counter.storage.map.borrow().get("claim:event:new"),
        Some(&json!(1))
    );
}
