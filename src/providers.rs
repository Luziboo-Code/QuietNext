//! 设置 › AI 配置 的供应商预设: one OpenAI-compatible endpoint per provider, so
//! the endpoint and model can be picked instead of typed. Every entry stays
//! editable afterwards; user-made profiles from `Preferences::ai_profiles` sit
//! between the presets and 自定义 (nothing filled in).

use crate::settings::{prefs, tr};

/// The id stored in `Preferences::ai_provider` for 自定义.
pub const CUSTOM: &str = "custom";
/// User-made profiles get ids with this prefix.
pub const USER_PREFIX: &str = "user-";

pub struct Provider {
    /// Stable id, written to prefs. Not shown.
    pub id: String,
    /// Shown in the dropdown, in the interface language.
    pub name: String,
    /// The OpenAI-compatible base URL. Empty for 自定义.
    pub base: String,
    /// The models offered beside the model field; the first is filled in on
    /// picking the provider.
    pub models: Vec<String>,
}

fn builtin(id: &str, name: &str, base: &str, models: &[&str]) -> Provider {
    Provider { id: id.into(), name: name.into(), base: base.into(), models: models.iter().map(|m| (*m).to_string()).collect() }
}

/// The presets alone (without the user's own profiles or 自定义).
fn presets() -> Vec<Provider> {
    vec![
        builtin("commandcode", tr("Command Code", "Command Code"), "https://api.commandcode.ai/provider/v1",
            // Every model on one key; the docs' OpenAI-compatible route.
            &["deepseek/deepseek-v4-flash", "deepseek/deepseek-v4.1-flash"]),
        builtin("openai", tr("OpenAI", "OpenAI"), "https://api.openai.com/v1", &["gpt-4o-mini", "gpt-4o", "gpt-4.1", "o4-mini"]),
        builtin("deepseek", tr("DeepSeek 深度求索", "DeepSeek"), "https://api.deepseek.com/v1", &["deepseek-chat", "deepseek-reasoner"]),
        builtin("moonshot", tr("月之暗面 Kimi", "Moonshot Kimi"), "https://api.moonshot.cn/v1", &["moonshot-v1-8k", "moonshot-v1-32k", "moonshot-v1-128k"]),
        builtin("zhipu", tr("智谱 GLM", "Zhipu GLM"), "https://open.bigmodel.cn/api/paas/v4", &["glm-4-flash", "glm-4-air", "glm-4-plus"]),
        builtin("qwen", tr("通义千问", "Alibaba Qwen"), "https://dashscope.aliyuncs.com/compatible-mode/v1", &["qwen-plus", "qwen-turbo", "qwen-max"]),
        builtin("siliconflow", tr("硅基流动", "SiliconFlow"), "https://api.siliconflow.cn/v1", &["deepseek-ai/DeepSeek-V3", "Qwen/Qwen2.5-7B-Instruct"]),
        // 方舟's model is the endpoint id you created in its console.
        builtin("ark", tr("火山方舟", "Volcengine Ark"), "https://ark.cn-beijing.volces.com/api/v3", &["doubao-pro-32k"]),
        builtin("openrouter", tr("OpenRouter", "OpenRouter"), "https://openrouter.ai/api/v1", &["openai/gpt-4o-mini", "anthropic/claude-3.5-sonnet", "google/gemini-2.0-flash-001"]),
        builtin("groq", tr("Groq", "Groq"), "https://api.groq.com/openai/v1", &["llama-3.3-70b-versatile", "llama-3.1-8b-instant"]),
        builtin("ollama", tr("Ollama（本地）", "Ollama (local)"), "http://127.0.0.1:11434/v1", &["llama3.1", "qwen2.5", "deepseek-r1"]),
        builtin("lmstudio", tr("LM Studio（本地）", "LM Studio (local)"), "http://127.0.0.1:1234/v1", &["local-model"]),
    ]
}

/// Every provider: the presets, then the user's own profiles, then 自定义
/// last. The order is the dropdown's order.
pub fn all() -> Vec<Provider> {
    let mut v = presets();
    // 用户新建并保存的配置: name, endpoint and model as typed.
    for p in prefs().ai_profiles {
        if p.id.is_empty() || p.base.trim().is_empty() { continue }
        let models = if p.model.trim().is_empty() { vec![] } else { vec![p.model.trim().to_string()] };
        v.push(Provider { id: p.id, name: p.name, base: p.base, models });
    }
    v.push(builtin(CUSTOM, tr("自定义", "Custom"), "", &[]));
    v
}

/// Endpoints compare without surrounding space or a trailing slash.
fn norm(base: &str) -> &str { base.trim().trim_end_matches('/') }

/// The provider an endpoint belongs to, if it is one of the entries.
pub fn by_base(base: &str) -> Option<Provider> {
    let base = norm(base);
    if base.is_empty() { return None }
    all().into_iter().find(|p| !p.base.is_empty() && norm(&p.base) == base)
}

/// The id to store for an endpoint: the provider it matches, else 自定义.
pub fn id_for_base(base: &str) -> String { by_base(base).map_or_else(|| CUSTOM.to_string(), |p| p.id) }

/// The dropdown index for a saved choice. The stored id wins, so 自定义 stays
/// selected even while the endpoint still looks like a preset; only a config
/// that predates the ids falls back to matching on the endpoint.
pub fn index_of(id: &str, base: &str) -> (usize, bool) {
    let list = all();
    if let Some(i) = list.iter().position(|p| !id.is_empty() && p.id == id) {
        return (i, !list[i].base.is_empty());
    }
    match list.iter().position(|p| !p.base.is_empty() && norm(&p.base) == norm(base)) {
        Some(i) => (i, true),
        None => (list.len() - 1, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every preset has an absolute endpoint, ids and endpoints are unique, and
    /// 自定义 is last so the fallback index lands on it.
    #[test]
    fn presets_are_well_formed() {
        let list = presets();
        assert!(list.len() > 5);
        assert_eq!(all().last().unwrap().id, CUSTOM, "自定义 is the fallback entry");
        for p in &list {
            assert!(p.base.starts_with("http://") || p.base.starts_with("https://"), "{} has a URL", p.id);
            assert!(!p.models.is_empty(), "{} offers a model", p.id);
            assert!(!p.base.ends_with('/'), "{} has no trailing slash", p.id);
        }
        let mut ids: Vec<&str> = list.iter().map(|p| p.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), list.len(), "ids are unique");
        let mut bases: Vec<&str> = list.iter().map(|p| p.base.as_str()).filter(|b| !b.is_empty()).collect();
        let n = bases.len();
        bases.sort_unstable();
        bases.dedup();
        assert_eq!(bases.len(), n, "endpoints are unique");
    }

    /// 自定义 is a choice, not a side effect: the stored id decides, so picking
    /// it stays picked even while the endpoint has not been edited yet.
    #[test]
    fn custom_stays_selected() {
        let list = all();
        let last = list.len() - 1;
        // A saved config from before the ids: matched on the endpoint.
        let (i, known) = index_of("", "https://api.deepseek.com/v1/");
        assert!(known);
        assert_eq!(list[i].id, "deepseek");
        let (i, known) = index_of("", "https://example.invalid/v1");
        assert!(!known);
        assert_eq!(i, last);
        // The stored ids win over the endpoint.
        assert_eq!(index_of("custom", "https://api.deepseek.com/v1").0, last);
        assert_eq!(index_of("commandcode", "").0, 0);
        assert_eq!(id_for_base("https://api.commandcode.ai/provider/v1/"), "commandcode");
        assert_eq!(id_for_base("https://example.invalid/v1"), CUSTOM);
    }
}
