//! Persistent log of debugger hits.
//!
//! The debugger records every breakpoint hit in memory (debugger.rs keeps the
//! newest 500). That is exactly the evidence for "which instruction changed
//! this address", and it used to vanish the moment the session ended. This
//! module saves a named copy so the answer survives the process.
//!
//! Only durable evidence is stored: slot, thread, instruction address, the
//! disassembly text, the instruction bytes, the written value and the register
//! snapshot. The live process is not stored, and nothing here is replayed
//! against a new target.

use crate::debugger::HitRecord;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// How many named logs are kept before the oldest is dropped.
pub const MAX_LOGS: usize = 20;

/// One hit flattened for storage. The register snapshot is kept as ordered
/// name/value pairs so an old log does not depend on the register set of the
/// build that wrote it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedHit {
    #[serde(default)]
    pub slot: i32,
    pub address: u64,
    #[serde(default)]
    pub thread: u32,
    pub rip: u64,
    pub asm: String,
    #[serde(default)]
    pub bytes: Vec<u8>,
    #[serde(default)]
    pub written: Option<u64>,
    #[serde(default)]
    pub regs: Vec<(String, String)>,
}

/// A named, saved collection of hits from one debugging run.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HitLog {
    pub name: String,
    #[serde(default)]
    pub process_name: String,
    #[serde(default)]
    pub is_64bit: bool,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub taken_at: u64,
    #[serde(default)]
    pub hits: Vec<SavedHit>,
}

impl HitLog {
    /// Human line for a list row: "12 次命中 · game.exe · 3 小时前 · 标签：Boss".
    pub fn describe(&self, now: u64) -> String {
        let mut text = format!("{} 次命中", self.hits.len());
        if !self.process_name.is_empty() {
            text.push_str(" · ");
            text.push_str(&self.process_name);
        }
        let age = crate::snapshot::age_text(self.taken_at, now);
        if !age.is_empty() {
            text.push_str(" · ");
            text.push_str(&age);
        }
        let tags = crate::tags::line(&self.tags);
        if !tags.is_empty() {
            text.push_str(" · ");
            text.push_str(&tags);
        }
        text
    }
}

/// Snapshot the live hit records into a log.
pub fn take(
    name: &str,
    process_name: &str,
    is_64bit: bool,
    tags: &[String],
    records: &[HitRecord],
) -> HitLog {
    HitLog {
        name: name.trim().to_string(),
        process_name: process_name.to_string(),
        is_64bit,
        tags: crate::tags::normalize(tags.to_vec()),
        taken_at: crate::snapshot::now_secs(),
        hits: records
            .iter()
            .map(|record| SavedHit {
                slot: record.slot.0,
                address: record.address,
                thread: record.thread,
                rip: record.rip,
                asm: record.asm.clone(),
                bytes: record.bytes.clone(),
                written: record.written,
                regs: record.regs.rows(),
            })
            .collect(),
    }
}

/// Follows the other stores: hit logs are a user habit, not a property of a
/// directory, so they live under the per-user data folder.
pub fn path() -> PathBuf {
    crate::prefs::data_dir().join("hit-logs.json")
}

/// A missing or corrupt file is an empty list: a lost log is an annoyance, a
/// crash on launch is not.
pub fn load() -> Vec<HitLog> {
    let Ok(text) = std::fs::read_to_string(path()) else {
        return Vec::new();
    };
    let Ok(mut list) = serde_json::from_str::<Vec<HitLog>>(&text) else {
        return Vec::new();
    };
    list.retain(|log| !log.name.trim().is_empty());
    for log in &mut list {
        log.tags = crate::tags::normalize(log.tags.clone());
    }
    list
}

pub fn save(list: &[HitLog]) -> Result<(), String> {
    let text = serde_json::to_string_pretty(list)
        .map_err(|e| format!("无法序列化命中记录：{e}"))?;
    if let Some(dir) = path().parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("无法创建命中记录目录：{e}"))?;
    }
    std::fs::write(path(), text).map_err(|e| format!("无法写入命中记录文件：{e}"))
}

/// Insert or replace by name. New logs go to the front, the oldest beyond
/// MAX_LOGS is dropped. Same name is case-insensitive and ignores padding.
pub fn upsert(list: &mut Vec<HitLog>, log: HitLog) -> bool {
    let key = log.name.trim().to_string();
    let replaced = list
        .iter()
        .any(|item| item.name.eq_ignore_ascii_case(&key));
    list.retain(|item| !item.name.eq_ignore_ascii_case(&key));
    let mut log = log;
    log.name = key;
    list.insert(0, log);
    if list.len() > MAX_LOGS {
        list.truncate(MAX_LOGS);
    }
    replaced
}

pub fn find<'a>(list: &'a [HitLog], name: &str) -> Option<&'a HitLog> {
    let key = name.trim();
    list.iter().find(|log| log.name.eq_ignore_ascii_case(key))
}

/// Search by a free-text query and/or an exact tag.
///
/// The query is matched against the log name, the process name, the tags, and
/// every hit's disassembly text or instruction address. That last part matters
/// in practice: people remember "the instruction that wrote 999" long before
/// they remember the name they gave the log.
pub fn search<'a>(list: &'a [HitLog], query: &str, tag: &str) -> Vec<&'a HitLog> {
    let wanted = query.trim().to_lowercase();
    list.iter()
        .filter(|log| {
            if !tag.trim().is_empty() && !crate::tags::has(&log.tags, tag) {
                return false;
            }
            if wanted.is_empty() {
                return true;
            }
            if crate::tags::matches(query, &[&log.name, &log.process_name], &log.tags) {
                return true;
            }
            log.hits.iter().any(|hit| {
                hit.asm.to_lowercase().contains(&wanted)
                    || format!("{:X}", hit.rip).to_lowercase().contains(&wanted)
                    || format!("{:016X}", hit.address).to_lowercase().contains(&wanted)
            })
        })
        .collect()
}

/// Replace the tags of one log. Returns the number of tags now on it.
pub fn set_tags(list: &mut [HitLog], name: &str, raw: &str) -> Result<usize, String> {
    let key = name.trim();
    let log = list
        .iter_mut()
        .find(|log| log.name.eq_ignore_ascii_case(key))
        .ok_or_else(|| format!("没有名为「{key}」的命中记录"))?;
    log.tags = crate::tags::parse(raw);
    Ok(log.tags.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debugger::{RegSnapshot, Slot};

    fn record(rip: u64, asm: &str) -> HitRecord {
        HitRecord {
            slot: Slot(0),
            address: 0x1000,
            thread: 7,
            rip,
            asm: asm.to_string(),
            bytes: vec![0x90],
            written: Some(999),
            regs: RegSnapshot {
                rax: 1, rbx: 2, rcx: 3, rdx: 4, rsi: 5, rdi: 6, rbp: 7, rsp: 8,
                r8: 9, r9: 10, r10: 11, r11: 12, r12: 13, r13: 14, r14: 15, r15: 16,
                rip,
                rflags: 0,
            },
            at: std::time::Instant::now(),
        }
    }

    #[test]
    fn a_log_keeps_the_evidence_it_was_taken_from() {
        let log = take("金币写入", "game.exe", true, &["Boss".to_string()], &[record(0x7FF6_1000, "mov [rax], ecx")]);
        assert_eq!(log.hits.len(), 1);
        assert_eq!(log.hits[0].rip, 0x7FF6_1000);
        assert_eq!(log.hits[0].written, Some(999));
        assert_eq!(log.tags, vec!["Boss"]);
        assert!(log.describe(0).contains("1 次命中"));
    }

    #[test]
    fn a_log_round_trips_through_json() {
        let log = take("A", "game.exe", true, &["钱".to_string()], &[record(0x10, "inc eax")]);
        let text = serde_json::to_string(&log).unwrap();
        let back: HitLog = serde_json::from_str(&text).unwrap();
        assert_eq!(back.hits[0].asm, "inc eax");
        assert_eq!(back.tags, vec!["钱"]);
    }

    #[test]
    fn an_old_log_without_new_fields_still_loads() {
        let old = r#" [{"name":"老记录","hits":[{"address":4096,"rip":8192,"asm":"nop"}]}] "#;
        let back: Vec<HitLog> = serde_json::from_str(old).unwrap();
        assert_eq!(back[0].name, "老记录");
        assert!(back[0].tags.is_empty());
        assert_eq!(back[0].hits[0].address, 4096);
    }

    #[test]
    fn search_finds_a_log_by_tag_name_or_instruction() {
        let mut list = Vec::new();
        upsert(&mut list, take("金币写入", "game.exe", true, &["Boss".to_string()], &[record(0x10, "mov [rax], ecx")]));
        upsert(&mut list, take("血量读取", "game.exe", true, &["HP".to_string()], &[record(0x20, "cmp dword ptr [rbx], 0")]));
        assert_eq!(search(&list, "boss", "").len(), 1);
        assert_eq!(search(&list, "", "HP").len(), 1);
        assert_eq!(search(&list, "血量", "").len(), 1);
        assert_eq!(search(&list, "rax", "").len(), 1);
        assert_eq!(search(&list, "", "").len(), 2);
    }

    #[test]
    fn upsert_replaces_by_name_and_caps_the_list() {
        let mut list = Vec::new();
        for i in 0..(MAX_LOGS + 3) {
            upsert(&mut list, take(&format!("l{i}"), "", true, &[], &[record(0x10, "nop")]));
        }
        assert_eq!(list.len(), MAX_LOGS);
        assert_eq!(list[0].name, format!("l{}", MAX_LOGS + 2));
        let replaced = upsert(&mut list, take("l3", "", true, &[], &[]));
        assert!(replaced);
    }

    #[test]
    fn set_tags_replaces_and_normalises() {
        let mut list = vec![take("A", "", true, &[], &[record(0x10, "nop")])];
        assert_eq!(set_tags(&mut list, "a", " Boss, boss ，钱 ").unwrap(), 2);
        assert_eq!(list[0].tags, vec!["Boss", "钱"]);
        assert!(set_tags(&mut list, "missing", "x").is_err());
    }
}
