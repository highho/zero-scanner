//! 排查过程的可回放记录。
//!
//! 一次完整的排查是「连接 → 扫描 → 收窄 → 加入列表 → 打补丁」这样一串动作。
//! 记下来的价值有两层：一是自己下次照着走一遍，二是把它当成一份能贴给别人的说明。
//! 所以这里只存**怎么做**（类型、条件、数值、地址），不存扫描结果——
//! 结果每次都不一样，存了也没法比对；步骤重放一遍自然会得到同一批地址。

use crate::model::{ScanType, VType};
use serde::{Deserialize, Serialize};

/// 一次排查里的一步。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Step {
    /// 连上某个进程。
    Attach { process: String },
    /// 一次扫描（首次或收窄）。
    Scan {
        vtype: String,
        scan_type: String,
        #[serde(default)]
        value1: String,
        #[serde(default)]
        value2: String,
        #[serde(default)]
        fast: bool,
    },
    /// 把某个地址加入地址列表。
    Add { address: u64, desc: String },
    /// 在某个地址上打补丁。
    Patch { address: u64, bytes: Vec<u8> },
    /// 一句人话备注（「这里换了张地图」之类），回放时读给人看。
    Note { text: String },
}

/// 一份可回放的排查。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Recipe {
    pub name: String,
    #[serde(default)]
    pub process: String,
    /// Short labels typed at save time. Defaulted so records written before
    /// tags existed still load.
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub steps: Vec<Step>,
}

impl Step {
    /// 一行能读懂的说明，界面上直接显示。
    pub fn describe(&self) -> String {
        match self {
            Step::Attach { process } => format!("连接 {process}"),
            Step::Scan {
                vtype,
                scan_type,
                value1,
                value2,
                ..
            } => {
                let ty = vtype_from_name(vtype).short();
                let mode = scan_type_from_name(scan_type);
                if mode.needs_two() {
                    format!("扫描 {ty} · {} {value1}..{value2}", mode.label())
                } else if mode.needs_value() {
                    format!("扫描 {ty} · {} {value1}", mode.label())
                } else {
                    format!("扫描 {ty} · {}", mode.label())
                }
            }
            Step::Add { address, desc } => {
                if desc.is_empty() {
                    format!("加入 {address:016X}")
                } else {
                    format!("加入 {address:016X}（{desc}）")
                }
            }
            Step::Patch { address, bytes } => {
                format!("补丁 {address:016X} ← {}", hex_bytes(bytes))
            }
            Step::Note { text } => text.clone(),
        }
    }
}

/// 把字节渲染成 90 90 C3 这种形式。
pub fn hex_bytes(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// 名字解析：回放记录里存的是可读名字，读回来要能还原成枚举。
pub fn vtype_from_name(name: &str) -> VType {
    crate::session::vtype_from_name(name)
}

pub fn scan_type_from_name(name: &str) -> ScanType {
    crate::scanpreset::scan_type_from_name(name)
}

impl Recipe {
    pub fn new(name: &str, process: &str) -> Self {
        Self {
            name: name.trim().to_string(),
            process: process.to_string(),
            tags: Vec::new(),
            steps: Vec::new(),
        }
    }

    /// 记一步。
    pub fn push(&mut self, step: Step) {
        if self.steps.len() < MAX_STEPS {
            self.steps.push(step);
        }
    }

    /// 一句概括：几步、连的是谁。
    pub fn describe(&self) -> String {
        let mut text = if self.process.is_empty() {
            format!("{} 步", self.steps.len())
        } else {
            format!("{} 步 · {}", self.steps.len(), self.process)
        };
        let tags = crate::tags::line(&self.tags);
        if !tags.is_empty() {
            text.push_str(" · ");
            text.push_str(&tags);
        }
        text
    }

    /// 导出成一份能贴给别人的 Markdown。
    pub fn render(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("# {}\n\n", self.name));
        if !self.process.is_empty() {
            out.push_str(&format!("目标进程：{}\n\n", self.process));
        }
        if self.steps.is_empty() {
            out.push_str("（还没有记录任何步骤）\n");
            return out;
        }
        out.push_str("## 步骤\n\n");
        for (i, step) in self.steps.iter().enumerate() {
            out.push_str(&format!("{}. {}\n", i + 1, step.describe()));
        }
        out.push_str("\n## 回放\n\n");
        out.push_str("按上面的顺序走一遍，每一步都在同一个进程里做，最后会得到同一批地址。\n");
        out
    }
}

/// 记录上限。一次排查通常十几步，给到 200 步足够，也防止误点把文件撑大。
pub const MAX_STEPS: usize = 200;

/// 最多留几份记录。
pub const MAX_RECIPES: usize = 20;

/// 存储位置：跟着用户数据目录走，和扫描预设、快照放一起。
pub fn path() -> std::path::PathBuf {
    crate::prefs::data_dir().join("replays.json")
}

/// 读。文件缺失、损坏、空列表都回退成空 Vec——回放记录是附加价值，不能因为读不出来就挡住启动。
pub fn load() -> Vec<Recipe> {
    let Ok(text) = std::fs::read_to_string(path()) else {
        return Vec::new();
    };
    let Ok(mut list) = serde_json::from_str::<Vec<Recipe>>(&text) else {
        return Vec::new();
    };
    list.retain(|r| !r.name.trim().is_empty());
    list
}

pub fn save(list: &[Recipe]) -> Result<(), String> {
    let text = serde_json::to_string_pretty(list).map_err(|e| e.to_string())?;
    if let Some(dir) = path().parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(path(), text).map_err(|e| e.to_string())
}

/// 按名字找，不分大小写、忽略首尾空白。
pub fn find<'a>(list: &'a [Recipe], name: &str) -> Option<&'a Recipe> {
    let key = name.trim();
    list.iter().find(|r| r.name.eq_ignore_ascii_case(key))
}

/// 按自由文本和/或标签检索。
///
/// 查询词匹配名字、进程名、标签，以及每一步的说明文本。最后一项是关键：
/// 用户常常记得「那次打补丁的记录」，却记不得自己给它起了什么名字。
pub fn search<'a>(list: &'a [Recipe], query: &str, tag: &str) -> Vec<&'a Recipe> {
    let wanted = query.trim().to_lowercase();
    list.iter()
        .filter(|recipe| {
            if !tag.trim().is_empty() && !crate::tags::has(&recipe.tags, tag) {
                return false;
            }
            if wanted.is_empty() {
                return true;
            }
            if crate::tags::matches(query, &[&recipe.name, &recipe.process], &recipe.tags) {
                return true;
            }
            recipe
                .steps
                .iter()
                .any(|step| step.describe().to_lowercase().contains(&wanted))
        })
        .collect()
}

/// 替换一份记录的标签，返回现有标签数。
pub fn set_tags(list: &mut [Recipe], name: &str, raw: &str) -> Result<usize, String> {
    let key = name.trim();
    let recipe = list
        .iter_mut()
        .find(|r| r.name.eq_ignore_ascii_case(key))
        .ok_or_else(|| format!("没有名为「{key}」的排查记录"))?;
    recipe.tags = crate::tags::parse(raw);
    Ok(recipe.tags.len())
}

/// 存一份。同名原地替换并提到最前；新条目插最前；超过上限丢最旧的。
/// 返回 true 表示替换了已有同名条目。
pub fn upsert(list: &mut Vec<Recipe>, recipe: Recipe) -> bool {
    let name = recipe.name.trim().to_string();
    let replaced = list.iter().any(|r| r.name.eq_ignore_ascii_case(&name));
    list.retain(|r| !r.name.eq_ignore_ascii_case(&name));
    let mut recipe = recipe;
    recipe.name = name;
    list.insert(0, recipe);
    if list.len() > MAX_RECIPES {
        list.truncate(MAX_RECIPES);
    }
    replaced
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(value: &str) -> Step {
        Step::Scan {
            vtype: "i32".to_string(),
            scan_type: "exact".to_string(),
            value1: value.to_string(),
            value2: String::new(),
            fast: false,
        }
    }

    #[test]
    fn a_step_reads_like_a_sentence() {
        let text = scan("9900").describe();
        assert!(text.contains("9900"), "{text}");
        assert!(text.contains("扫描"), "{text}");
    }

    #[test]
    fn a_range_scan_shows_both_bounds() {
        let step = Step::Scan {
            vtype: "f32".to_string(),
            scan_type: "between".to_string(),
            value1: "1.5".to_string(),
            value2: "9.5".to_string(),
            fast: true,
        };
        let text = step.describe();
        assert!(text.contains("1.5"), "{text}");
        assert!(text.contains("9.5"), "{text}");
    }

    #[test]
    fn a_value_free_scan_does_not_invent_a_number() {
        let step = Step::Scan {
            vtype: "auto".to_string(),
            scan_type: "unknown".to_string(),
            value1: String::new(),
            value2: String::new(),
            fast: false,
        };
        let text = step.describe();
        assert!(text.contains("未知初值"), "{text}");
        assert!(!text.contains("  "), "empty value leaked: {text}");
    }

    #[test]
    fn a_patch_shows_its_bytes() {
        let step = Step::Patch {
            address: 0x7FF6_A1B2_C010,
            bytes: vec![0x90, 0x90, 0xC3],
        };
        assert!(step.describe().contains("90 90 C3"), "{}", step.describe());
    }

    #[test]
    fn the_recipe_renders_as_markdown() {
        let mut recipe = Recipe::new("金币排查", "game.exe");
        recipe.push(scan("9900"));
        recipe.push(Step::Add {
            address: 0x1000,
            desc: "金币".to_string(),
        });
        let text = recipe.render();
        assert!(text.contains("# 金币排查"), "{text}");
        assert!(text.contains("game.exe"), "{text}");
        assert!(text.contains("1. "), "{text}");
        assert!(text.contains("2. "), "{text}");
    }

    #[test]
    fn an_empty_recipe_says_so() {
        let recipe = Recipe::new("空的", "");
        assert!(recipe.render().contains("还没有记录任何步骤"));
        assert_eq!(recipe.describe(), "0 步");
    }

    #[test]
    fn a_recipe_round_trips_through_json() {
        let mut recipe = Recipe::new("往返", "game.exe");
        recipe.push(scan("9900"));
        recipe.push(Step::Note {
            text: "换了一张地图".to_string(),
        });
        let text = serde_json::to_string(&recipe).unwrap();
        let back: Recipe = serde_json::from_str(&text).unwrap();
        assert_eq!(back.name, "往返");
        assert_eq!(back.steps.len(), 2);
    }

    #[test]
    fn saving_the_same_name_replaces_instead_of_piling_up() {
        let mut list = Vec::new();
        upsert(&mut list, Recipe::new("A", "game.exe"));
        let replaced = upsert(&mut list, Recipe::new("a", "game.exe"));
        assert!(replaced, "case-different name should replace");
        assert_eq!(list.len(), 1);
    }

    #[test]
    fn the_newest_recipe_sits_first() {
        let mut list = Vec::new();
        upsert(&mut list, Recipe::new("旧", ""));
        upsert(&mut list, Recipe::new("新", ""));
        assert_eq!(list[0].name, "新");
    }

    #[test]
    fn the_list_is_capped() {
        let mut list = Vec::new();
        for i in 0..(MAX_RECIPES + 5) {
            upsert(&mut list, Recipe::new(&format!("r{i}"), ""));
        }
        assert_eq!(list.len(), MAX_RECIPES);
    }

    #[test]
    fn a_name_is_found_regardless_of_case_and_padding() {
        let mut list = Vec::new();
        upsert(&mut list, Recipe::new("Gold Run", ""));
        assert!(find(&list, "  gold run  ").is_some());
        assert!(find(&list, "nothing").is_none());
    }

    #[test]
    fn an_old_record_without_new_fields_still_loads() {
        let old = r#"[{"name":"老记录","process":"game.exe","steps":[{"kind":"note","text":"只有一句话"}]}]"#;
        let list: Vec<Recipe> = serde_json::from_str(old).unwrap();
        assert_eq!(list[0].steps.len(), 1);
        assert!(list[0].tags.is_empty());
    }

    #[test]
    fn tags_round_trip_and_show_in_the_description() {
        let mut recipe = Recipe::new("金币排查", "game.exe");
        recipe.tags = vec!["Boss".to_string(), "钱".to_string()];
        assert!(recipe.describe().contains("标签：Boss · 钱"));
        let text = serde_json::to_string(&recipe).unwrap();
        let back: Recipe = serde_json::from_str(&text).unwrap();
        assert_eq!(back.tags, vec!["Boss", "钱"]);
    }

    #[test]
    fn search_matches_name_tag_and_step_text() {
        let mut a = Recipe::new("金币排查", "game.exe");
        a.tags = vec!["Boss".to_string()];
        a.push(scan("9900"));
        let mut b = Recipe::new("血量", "other.exe");
        b.tags = vec!["HP".to_string()];
        b.push(Step::Note { text: "这里换了张地图".to_string() });
        let list = vec![a, b];
        assert_eq!(search(&list, "boss", "").len(), 1);
        assert_eq!(search(&list, "", "HP").len(), 1);
        assert_eq!(search(&list, "地图", "").len(), 1);
        assert_eq!(search(&list, "other.exe", "").len(), 1);
        assert_eq!(search(&list, "", "").len(), 2);
        assert_eq!(search(&list, "nope", "").len(), 0);
    }

    #[test]
    fn set_tags_replaces_and_reports_missing() {
        let mut list = vec![Recipe::new("A", "game.exe")];
        assert_eq!(set_tags(&mut list, " a ", "Boss, boss，钱").unwrap(), 2);
        assert_eq!(list[0].tags, vec!["Boss", "钱"]);
        assert!(set_tags(&mut list, "missing", "x").is_err());
    }
}
