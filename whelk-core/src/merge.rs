#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MergeEntry {
    pub device: String,
    pub seq: u64,
    pub timestamp: i64,
    pub event_json: String,
}

pub const MERGE_ORDER_SQL: &str = "seq, device";

#[uniffi::export]
pub fn merge_order_sql() -> String {
    MERGE_ORDER_SQL.to_string()
}

#[uniffi::export]
pub fn merge_log(entries: Vec<MergeEntry>) -> Vec<MergeEntry> {
    let mut out = entries;
    out.sort_unstable_by(|a, b| {
        a.seq
            .cmp(&b.seq)
            .then_with(|| a.device.cmp(&b.device))
            .then_with(|| a.timestamp.cmp(&b.timestamp))
            .then_with(|| a.event_json.cmp(&b.event_json))
    });
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(device: &str, seq: u64, event_json: &str) -> MergeEntry {
        MergeEntry {
            device: device.to_string(),
            seq,
            timestamp: 1_700_000_000 + seq as i64,
            event_json: event_json.to_string(),
        }
    }

    fn order(entries: &[MergeEntry]) -> Vec<(String, u64)> {
        merge_log(entries.to_vec())
            .into_iter()
            .map(|e| (e.device, e.seq))
            .collect()
    }

    #[test]
    fn an_empty_log_merges_to_nothing() {
        assert_eq!(merge_log(Vec::new()), Vec::new());
    }

    #[test]
    fn one_device_keeps_its_own_seq_order() {
        let a = entry("aa", 0, "q");
        let b = entry("aa", 1, "r");
        let c = entry("aa", 2, "s");
        assert_eq!(
            order(&[c.clone(), a.clone(), b.clone()]),
            vec![
                ("aa".to_string(), 0),
                ("aa".to_string(), 1),
                ("aa".to_string(), 2)
            ]
        );
    }

    #[test]
    fn a_colliding_seq_breaks_the_tie_by_device() {
        let entries = [entry("bb", 5, "z"), entry("aa", 5, "x")];
        assert_eq!(
            order(&entries),
            vec![("aa".to_string(), 5), ("bb".to_string(), 5)]
        );
    }

    #[test]
    fn the_divergent_tails_interleave_at_the_colliding_seq() {
        let shared = entry("aa", 4, "shared");
        let a_five = entry("aa", 5, "a-note-x");
        let a_six = entry("aa", 6, "a-note-y");
        let b_five = entry("bb", 5, "b-note-z");
        assert_eq!(
            order(&[
                a_six.clone(),
                b_five.clone(),
                shared.clone(),
                a_five.clone()
            ]),
            vec![
                ("aa".to_string(), 4),
                ("aa".to_string(), 5),
                ("bb".to_string(), 5),
                ("aa".to_string(), 6),
            ]
        );
    }

    #[test]
    fn the_order_is_the_same_whatever_order_the_segments_arrive_in() {
        let entries = vec![
            entry("aa", 0, "one"),
            entry("bb", 0, "two"),
            entry("aa", 1, "three"),
            entry("cc", 1, "four"),
            entry("bb", 2, "five"),
        ];
        let forward = merge_log(entries.clone());
        let mut reversed = entries.clone();
        reversed.reverse();
        assert_eq!(merge_log(reversed), forward);
        let mut rotated = entries;
        rotated.rotate_left(2);
        assert_eq!(merge_log(rotated), forward);
    }

    #[test]
    fn the_same_seq_and_device_delivered_twice_collapses_to_one_entry() {
        let once = entry("aa", 3, "hello");
        let forward = merge_log(vec![once.clone(), once.clone(), once.clone()]);
        assert_eq!(forward, vec![once]);
    }

    #[test]
    fn a_forked_seq_keeps_both_entries_rather_than_dropping_one_silently() {
        let mut fork_a = entry("aa", 7, "first-write");
        fork_a.timestamp = 100;
        let mut fork_b = entry("aa", 7, "second-write");
        fork_b.timestamp = 200;
        let forward = merge_log(vec![fork_a.clone(), fork_b.clone()]);
        let backward = merge_log(vec![fork_b, fork_a]);
        assert_eq!(forward.len(), 2);
        assert_eq!(forward, backward);
        assert_eq!(forward[0].timestamp, 100);
    }

    #[test]
    fn device_keys_sort_as_bytes_so_every_client_agrees() {
        let entries = [
            entry("f00d", 0, "d"),
            entry("00ff", 0, "a"),
            entry("0f0f", 0, "b"),
        ];
        assert_eq!(
            order(&entries),
            vec![
                ("00ff".to_string(), 0),
                ("0f0f".to_string(), 0),
                ("f00d".to_string(), 0),
            ]
        );
    }

    #[test]
    fn a_merge_of_merges_equals_the_merge_of_everything() {
        let a = vec![
            entry("aa", 0, "a0"),
            entry("aa", 1, "a1"),
            entry("bb", 0, "b0"),
        ];
        let b = vec![
            entry("bb", 1, "b1"),
            entry("aa", 1, "a1"),
            entry("cc", 0, "c0"),
        ];
        let incremental = merge_log([merge_log(a.clone()), merge_log(b.clone())].concat());
        let all_at_once = merge_log([a, b].concat());
        assert_eq!(incremental, all_at_once);
    }

    #[test]
    fn device_keys_of_different_lengths_still_sort_as_bytes() {
        let entries = [
            entry("beef", 0, "long"),
            entry("bee", 0, "short"),
            entry("bg", 0, "not-hex"),
        ];
        assert_eq!(
            order(&entries),
            vec![
                ("bee".to_string(), 0),
                ("beef".to_string(), 0),
                ("bg".to_string(), 0),
            ]
        );
    }

    #[test]
    fn a_long_offline_run_interleaves_across_every_colliding_seq() {
        let mut entries = Vec::new();
        for seq in 0..20 {
            entries.push(entry("aa", seq, &format!("a{seq}")));
        }
        for seq in 0..3 {
            entries.push(entry("bb", seq, &format!("b{seq}")));
        }
        let merged = order(&entries);
        assert_eq!(merged.len(), 23);
        assert_eq!(
            &merged[0..6],
            &[
                ("aa".to_string(), 0),
                ("bb".to_string(), 0),
                ("aa".to_string(), 1),
                ("bb".to_string(), 1),
                ("aa".to_string(), 2),
                ("bb".to_string(), 2),
            ]
        );
        assert_eq!(merged[6], ("aa".to_string(), 3));
    }

    #[test]
    fn every_field_that_equality_compares_also_orders_so_distinct_entries_never_tie() {
        let base = entry("aa", 5, "x");

        let mut later = base.clone();
        later.timestamp += 1;
        assert_eq!(
            merge_log(vec![later.clone(), base.clone()]),
            vec![base.clone(), later]
        );

        let mut other_payload = base.clone();
        other_payload.event_json = "y".to_string();
        let by_payload = merge_log(vec![other_payload, base.clone()]);
        assert_eq!(by_payload.len(), 2);
        assert_eq!(by_payload[0].event_json, "x");
        assert_eq!(by_payload[1].event_json, "y");
    }
}
