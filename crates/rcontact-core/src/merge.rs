//! Deterministic 3-way merge of two concurrent versions of one record.
//!
//! * Fields changed on only one side are taken from that side (so editing a
//!   phone number on the PC and a note on the iPhone both survive).
//! * Logins (`credentials`) are merged per login id; if both sides changed the
//!   same login differently the winner keeps the original and the loser is
//!   kept as an extra "(conflict copy)" login — a password is never dropped.
//! * Any other field changed differently on both sides → winner's value,
//!   and the loser's whole version is returned as a separate conflict-copy record.
//! * The winner is the side with the newer `updated_at`, tie-broken by the
//!   larger `device_id`, so every device computes the identical result.

use serde_json::{Map, Value};

/// Keys that are metadata, not content.
const META_KEYS: [&str; 3] = ["id", "updated_at", "device_id"];

#[derive(Debug, Clone, Copy)]
pub struct Version<'a> {
    pub updated_at: i64,
    pub device_id: &'a str,
}

impl Version<'_> {
    fn beats(&self, other: &Version<'_>) -> bool {
        (self.updated_at, self.device_id) > (other.updated_at, other.device_id)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MergeOutcome {
    pub merged: Value,
    /// Loser's full version when non-login fields collided.
    pub conflict_copy: Option<Value>,
    /// Number of colliding fields/logins.
    pub conflicts: usize,
}

fn obj(v: &Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap_or_default()
}

/// Content equality ignoring metadata keys.
pub fn content_eq(a: &Value, b: &Value) -> bool {
    let strip = |v: &Value| {
        let mut m = obj(v);
        for k in META_KEYS {
            m.remove(k);
        }
        m
    };
    strip(a) == strip(b)
}

/// Deterministic UUID for a conflict copy so every device creates the same one.
pub fn conflict_id(original: &str, loser: &Version<'_>) -> String {
    let name = format!("{original}|{}|{}", loser.device_id, loser.updated_at);
    uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, name.as_bytes()).to_string()
}

/// Merge `local` and `remote` given their common ancestor `base` (if known).
pub fn merge_records(
    base: Option<&Value>,
    local: &Value,
    local_v: Version<'_>,
    remote: &Value,
    remote_v: Version<'_>,
) -> MergeOutcome {
    let remote_wins = remote_v.beats(&local_v);
    let (win, win_v, lose, lose_v) = if remote_wins {
        (remote, remote_v, local, local_v)
    } else {
        (local, local_v, remote, remote_v)
    };
    let base_m = base.map(obj).unwrap_or_default();
    let win_m = obj(win);
    let lose_m = obj(lose);

    let mut keys: Vec<String> = win_m.keys().chain(lose_m.keys()).cloned().collect();
    keys.sort();
    keys.dedup();

    let mut merged = Map::new();
    let mut conflicts = 0;
    let mut field_collision = false;
    for k in keys {
        if META_KEYS.contains(&k.as_str()) {
            if let Some(v) = win_m.get(&k) {
                merged.insert(k, v.clone());
            }
            continue;
        }
        let b = base_m.get(&k);
        let w = win_m.get(&k);
        let l = lose_m.get(&k);
        let value = if w == l || (base.is_some() && b == l) {
            w.cloned() // equal, or only the winner changed
        } else if base.is_some() && b == w {
            l.cloned() // only loser changed
        } else if k == "shared_links" {
            Some(merge_shared_links(w, l))
        } else if k == "credentials" {
            let (v, n) = merge_credentials(b, w, l, &lose_v);
            conflicts += n;
            Some(v)
        } else if is_empty_value(l) {
            w.cloned()
        } else if is_empty_value(w) {
            l.cloned()
        } else {
            conflicts += 1;
            field_collision = true;
            w.cloned()
        };
        if let Some(v) = value {
            merged.insert(k, v);
        }
    }
    // Merged metadata: newest timestamp, winner's device.
    merged.insert(
        "updated_at".into(),
        Value::from(local_v.updated_at.max(remote_v.updated_at)),
    );
    merged.insert("device_id".into(), Value::from(win_v.device_id));

    let conflict_copy = if field_collision {
        let mut copy = lose_m.clone();
        let orig_id = win_m
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        copy.insert("id".into(), Value::from(conflict_id(&orig_id, &lose_v)));
        copy.insert("conflict_of".into(), Value::from(orig_id));
        // A copy carries its logins too — but they already live in the merged
        // record, so drop them to avoid duplicates.
        if copy.contains_key("credentials") {
            copy.insert("credentials".into(), Value::Array(vec![]));
        }
        if let Some(Value::Array(cats)) = copy.get_mut("categories") {
            if !cats.iter().any(|c| c == "Sync conflict") {
                cats.push(Value::from("Sync conflict"));
            }
        }
        Some(Value::Object(copy))
    } else {
        None
    };
    MergeOutcome {
        merged: Value::Object(merged),
        conflict_copy,
        conflicts,
    }
}

fn is_empty_value(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.is_empty(),
        Some(Value::Array(a)) => a.is_empty(),
        _ => false,
    }
}

fn by_id(v: Option<&Value>) -> Vec<(String, Value)> {
    v.and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .map(|c| {
                    (
                        c.get("id")
                            .and_then(|i| i.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        c.clone(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

fn merge_credentials(
    base: Option<&Value>,
    win: Option<&Value>,
    lose: Option<&Value>,
    lose_v: &Version<'_>,
) -> (Value, usize) {
    let base = by_id(base);
    let win = by_id(win);
    let lose = by_id(lose);
    let find = |list: &[(String, Value)], id: &str| {
        list.iter().find(|(i, _)| i == id).map(|(_, v)| v.clone())
    };
    let mut out = Vec::new();
    let mut conflicts = 0;
    let mut ids: Vec<String> = win.iter().map(|(i, _)| i.clone()).collect();
    for (i, _) in lose.iter().chain(base.iter()) {
        if !ids.contains(i) {
            ids.push(i.clone());
        }
    }
    for id in ids {
        let b = find(&base, &id);
        let w = find(&win, &id);
        let l = find(&lose, &id);
        match (b, w, l) {
            (_, Some(w), Some(l)) if w == l => out.push(w),
            (Some(b), Some(w), Some(l)) if b == l => out.push(w),
            (Some(b), Some(w), Some(l)) if b == w => out.push(l),
            (_, Some(mut w), Some(mut l)) => {
                // both edited the same login differently — keep both, and give
                // both the union of their password histories (never lose one).
                conflicts += 1;
                let history = merge_history(w.get("password_history"), l.get("password_history"));
                for side in [&mut w, &mut l] {
                    if let Some(o) = side.as_object_mut() {
                        if history.as_array().is_some_and(|a| !a.is_empty()) {
                            o.insert("password_history".into(), history.clone());
                        }
                    }
                }
                out.push(w);
                let new_id = conflict_id(&id, lose_v);
                if let Some(o) = l.as_object_mut() {
                    o.insert("id".into(), Value::from(new_id));
                    let label = o
                        .get("label")
                        .and_then(|s| s.as_str())
                        .unwrap_or("Login")
                        .to_string();
                    o.insert(
                        "label".into(),
                        Value::from(format!("{label} (conflict copy)")),
                    );
                }
                out.push(l);
            }
            // added on one side only
            (None, Some(w), None) => out.push(w),
            (None, None, Some(l)) => out.push(l),
            // deleted on one side: keep it if the other side edited it
            (Some(b), Some(w), None) => {
                if w != b {
                    out.push(w)
                }
            }
            (Some(b), None, Some(l)) if l != b => out.push(l),
            _ => {}
        }
    }
    (Value::Array(out), conflicts)
}

/// Union of two password histories: dedup by (password, changed_at), oldest
/// first, capped at [`crate::model::PASSWORD_HISTORY_CAP`].
fn merge_history(a: Option<&Value>, b: Option<&Value>) -> Value {
    let mut all: Vec<Value> = Vec::new();
    for list in [a, b].into_iter().flatten() {
        for e in list.as_array().into_iter().flatten() {
            if !all.contains(e) {
                all.push(e.clone());
            }
        }
    }
    all.sort_by_key(|e| e.get("changed_at").and_then(|t| t.as_i64()).unwrap_or(0));
    let extra = all.len().saturating_sub(crate::model::PASSWORD_HISTORY_CAP);
    all.drain(..extra);
    Value::Array(all)
}

/// Union of share links by target vault; the newer `shared_at` wins.
fn merge_shared_links(w: Option<&Value>, l: Option<&Value>) -> Value {
    let mut out: Vec<Value> = Vec::new();
    for list in [w, l].into_iter().flatten() {
        for link in list.as_array().into_iter().flatten() {
            let target = link.get("target_vault_id");
            let ts = |v: &Value| v.get("shared_at").and_then(|t| t.as_i64()).unwrap_or(0);
            match out.iter_mut().find(|o| o.get("target_vault_id") == target) {
                Some(existing) if ts(link) > ts(existing) => *existing = link.clone(),
                Some(_) => {}
                None => out.push(link.clone()),
            }
        }
    }
    out.sort_by(|a, b| {
        a.get("target_vault_id")
            .and_then(|v| v.as_str())
            .cmp(&b.get("target_vault_id").and_then(|v| v.as_str()))
    });
    Value::Array(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn v(ts: i64, d: &str) -> Version<'_> {
        Version {
            updated_at: ts,
            device_id: d,
        }
    }

    #[test]
    fn disjoint_field_edits_both_survive() {
        let base = json!({"id":"1","phone":"111","note1":"hello","updated_at":1,"device_id":"a"});
        let local = json!({"id":"1","phone":"222","note1":"hello","updated_at":5,"device_id":"a"});
        let remote = json!({"id":"1","phone":"111","note1":"world","updated_at":6,"device_id":"b"});
        let out = merge_records(Some(&base), &local, v(5, "a"), &remote, v(6, "b"));
        assert_eq!(out.merged["phone"], "222");
        assert_eq!(out.merged["note1"], "world");
        assert!(out.conflict_copy.is_none());
        // symmetric
        let out2 = merge_records(Some(&base), &remote, v(6, "b"), &local, v(5, "a"));
        assert_eq!(out.merged, out2.merged);
    }

    #[test]
    fn same_field_collision_makes_copy() {
        let base = json!({"id":"1","phone":"111","categories":[]});
        let local = json!({"id":"1","phone":"222","categories":[]});
        let remote = json!({"id":"1","phone":"333","categories":[]});
        let out = merge_records(Some(&base), &local, v(5, "a"), &remote, v(5, "b"));
        assert_eq!(out.merged["phone"], "333"); // tie → larger device id wins
        let copy = out.conflict_copy.unwrap();
        assert_eq!(copy["phone"], "222");
        assert_eq!(copy["conflict_of"], "1");
        assert_eq!(copy["categories"][0], "Sync conflict");
        let out2 = merge_records(Some(&base), &remote, v(5, "b"), &local, v(5, "a"));
        assert_eq!(out2.merged, out.merged);
        assert_eq!(out2.conflict_copy.unwrap(), copy);
    }

    #[test]
    fn credential_conflict_keeps_both_passwords() {
        let base = json!({"id":"1","credentials":[{"id":"c1","label":"Bank","password":"old"}]});
        let local =
            json!({"id":"1","credentials":[{"id":"c1","label":"Bank","password":"pcPass"}]});
        let remote = json!({"id":"1","credentials":[{"id":"c1","label":"Bank","password":"phonePass"},{"id":"c2","label":"New","password":"n"}]});
        let out = merge_records(Some(&base), &local, v(10, "pc"), &remote, v(9, "phone"));
        let creds = out.merged["credentials"].as_array().unwrap();
        let pws: Vec<&str> = creds
            .iter()
            .map(|c| c["password"].as_str().unwrap())
            .collect();
        assert!(
            pws.contains(&"pcPass") && pws.contains(&"phonePass") && pws.contains(&"n"),
            "{pws:?}"
        );
        assert!(creds.iter().any(|c| c["label"] == "Bank (conflict copy)"));
        assert!(out.conflict_copy.is_none());
        let out2 = merge_records(Some(&base), &remote, v(9, "phone"), &local, v(10, "pc"));
        assert_eq!(out.merged, out2.merged);
    }

    #[test]
    fn deleted_login_vs_edit_keeps_edit() {
        let base = json!({"id":"1","credentials":[{"id":"c1","password":"a"}]});
        let local = json!({"id":"1","credentials":[]});
        let remote = json!({"id":"1","credentials":[{"id":"c1","password":"b"}]});
        let out = merge_records(Some(&base), &local, v(10, "x"), &remote, v(1, "y"));
        assert_eq!(out.merged["credentials"][0]["password"], "b");
    }

    #[test]
    fn password_history_survives_concurrent_login_edits() {
        let base = json!({"id":"1","credentials":[{"id":"c1","password":"v1"}]});
        let local = json!({"id":"1","credentials":[{"id":"c1","password":"pc",
            "password_history":[{"password":"v1","changed_at":10}]}]});
        let remote = json!({"id":"1","credentials":[{"id":"c1","password":"phone",
            "password_history":[{"password":"v1","changed_at":11},{"password":"x","changed_at":5}]}]});
        let out = merge_records(Some(&base), &local, v(20, "pc"), &remote, v(19, "phone"));
        let creds = out.merged["credentials"].as_array().unwrap();
        assert_eq!(creds.len(), 2);
        for c in creds {
            let h: Vec<&str> = c["password_history"]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| e["password"].as_str().unwrap())
                .collect();
            assert_eq!(h, vec!["x", "v1", "v1"], "oldest first, nothing lost");
        }
        let out2 = merge_records(Some(&base), &remote, v(19, "phone"), &local, v(20, "pc"));
        assert_eq!(out.merged, out2.merged);
    }

    #[test]
    fn password_history_kept_when_only_one_side_changed_login() {
        let base = json!({"id":"1","note1":"a","credentials":[{"id":"c1","password":"v1"}]});
        let local = json!({"id":"1","note1":"a","credentials":[{"id":"c1","password":"v2",
            "password_history":[{"password":"v1","changed_at":10}]}]});
        let remote = json!({"id":"1","note1":"b","credentials":[{"id":"c1","password":"v1"}]});
        let out = merge_records(Some(&base), &local, v(5, "a"), &remote, v(6, "b"));
        assert_eq!(out.merged["note1"], "b");
        assert_eq!(out.merged["credentials"][0]["password"], "v2");
        assert_eq!(
            out.merged["credentials"][0]["password_history"][0]["password"],
            "v1"
        );
    }

    #[test]
    fn shared_links_union_without_conflict_copy() {
        let base = json!({"id":"1","shared_links":[]});
        let local = json!({"id":"1","shared_links":[{"target_vault_id":"A","shared_at":5}]});
        let remote = json!({"id":"1","shared_links":[{"target_vault_id":"B","shared_at":6},{"target_vault_id":"A","shared_at":9}]});
        let out = merge_records(Some(&base), &local, v(5, "a"), &remote, v(6, "b"));
        let links = out.merged["shared_links"].as_array().unwrap();
        assert_eq!(links.len(), 2);
        assert_eq!(links[0]["target_vault_id"], "A");
        assert_eq!(links[0]["shared_at"], 9);
        assert!(out.conflict_copy.is_none());
    }
}
