//! 设置 › AI 配置 的供应商预设: one OpenAI-compatible endpoint per provider, so
//! the endpoint and model can be picked instead of typed. Every entry stays
//! editable afterwards; the last one is 自定义 (nothing filled in).

use crate::settings::tr;

/// The id stored in `Preferences::ai_provider` for 自定义.
pub const CUSTOM: &str = "custom";

pub struct Provider {
    /// Stable id, written to prefs. Not shown.
    pub id: &'static str,
    /// Shown in the dropdown, in the interface language.
    pub name: &'static str,
    /// The OpenAI-compatible base URL. Empty for 自定义.
    pub base: &'static str,
    /// The models offered beside the model field; the first is filled in on
    /// picking the provider.
    pub models: &'static [&'static str],
}

/// Every provider, 自定义 last. The order is the dropdown's order.
pub fn all() -> Vec<Provider> {
    vec![
        Provider {
            id: "commandcode",
            name: tr("Command Code", "Command Code"),
            // Every model on one key; the docs' OpenAI-compatible route.
            base: "https://api.commandcode.ai/provider/v1",
            models: &["deepseek/deepseek-v4-flash", "deepseek/deepseek-v4.1-flash"],
        },
        Provider {
            id: "openai",
            name: tr("OpenAI", "OpenAI"),
            base: "https://api.openai.com/v1",
            models: &["gpt-4o-mini", "gpt-4o", "gpt-4.1", "o4-mini"],
        },
        Provider {
            id: "deepseek",
            name: tr("DeepSeek 深度求索", "DeepSeek"),
            base: "https://api.deepseek.com/v1",
            models: &["deepseek-chat", "deepseek-reasoner"],
        },
        Provider {
            id: "moonshot",
            name: tr("月之暗面 Kimi", "Moonshot Kimi"),
            base: "https://api.moonshot.cn/v1",
            models: &["moonshot-v1-8k", "moonshot-v1-32k", "moonshot-v1-128k"],
        },
        Provider {
            id: "zhipu",
            name: tr("智谱 GLM", "Zhipu GLM"),
            base: "https://open.bigmodel.cn/api/paas/v4",
            models: &["glm-4-flash", "glm-4-air", "glm-4-plus"],
        },
        Provider {
            id: "qwen",
            name: tr("通义千问", "Alibaba Qwen"),
            base: "https://dashscope.aliyuncs.com/compatible-mode/v1",
            models: &["qwen-plus", "qwen-turbo", "qwen-max"],
        },
        Provider {
            id: "siliconflow",
            name: tr("硅基流动", "SiliconFlow"),
            base: "https://api.siliconflow.cn/v1",
            models: &["deepseek-ai/DeepSeek-V3", "Qwen/Qwen2.5-7B-Instruct"],
        },
        Provider {
            id: "ark",
            name: tr("火山方舟", "Volcengine Ark"),
            base: "https://ark.cn-beijing.volces.com/api/v3",
            // 方舟's model is the endpoint id you created in its console.
            models: &["doubao-pro-32k"],
        },
        Provider {
            id: "openrouter",
            name: tr("OpenRouter", "OpenRouter"),
            base: "https://openrouter.ai/api/v1",
            models: &["openai/gpt-4o-mini", "anthropic/claude-3.5-sonnet", "google/gemini-2.0-flash-001"],
        },
        Provider {
            id: "groq",
            name: tr("Groq", "Groq"),
            base: "https://api.groq.com/openai/v1",
            models: &["llama-3.3-70b-versatile", "llama-3.1-8b-instant"],
        },
        Provider {
            id: "ollama",
            name: tr("Ollama（本地）", "Ollama (local)"),
            base: "http://127.0.0.1:11434/v1",
            models: &["llama3.1", "qwen2.5", "deepseek-r1"],
        },
        Provider {
            id: "lmstudio",
            name: tr("LM Studio（本地）", "LM Studio (local)"),
            base: "http://127.0.0.1:1234/v1",
            models: &["local-model"],
        },
        Provider { id: CUSTOM, name: tr("自定义", "Custom"), base: "", models: &[] },
    ]
}

/// Endpoints compare without surrounding space or a trailing slash.
fn norm(base: &str) -> &str { base.trim().trim_end_matches('/') }

/// The provider an endpoint belongs to, if it is one of the presets.
pub fn by_base(base: &str) -> Option<Provider> {
    let base = norm(base);
    if base.is_empty() { return None }
    all().into_iter().find(|p| !p.base.is_empty() && norm(p.base) == base)
}

/// The id to store for an endpoint: the preset it matches, else 自定义.
pub fn id_for_base(base: &str) -> &'static str { by_base(base).map_or(CUSTOM, |p| p.id) }

/// The dropdown index for a saved choice. The stored id wins, so 自定义 stays
/// selected even while the endpoint still looks like a preset; only a config
/// that predates the ids falls back to matching on the endpoint.
pub fn index_of(id: &str, base: &str) -> (usize, bool) {
    let list = all();
    if let Some(i) = list.iter().position(|p| !id.is_empty() && p.id == id) {
        return (i, !list[i].base.is_empty());
    }
    match list.iter().position(|p| !p.base.is_empty() && norm(p.base) == norm(base)) {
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
        let list = all();
        assert!(list.len() > 5);
        assert_eq!(list.last().unwrap().id, CUSTOM, "自定义 is the fallback entry");
        for p in &list[..list.len() - 1] {
            assert!(p.base.starts_with("http://") || p.base.starts_with("https://"), "{} has a URL", p.id);
            assert!(!p.models.is_empty(), "{} offers a model", p.id);
            assert!(!p.base.ends_with('/'), "{} has no trailing slash", p.id);
        }
        let mut ids: Vec<&str> = list.iter().map(|p| p.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), list.len(), "ids are unique");
        let mut bases: Vec<&str> = list.iter().map(|p| p.base).filter(|b| !b.is_empty()).collect();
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
        let (i, known) = index_of("", "https://example.com/v1");
        assert!(!known);
        assert_eq!(i, last);
        // The stored ids win over the endpoint.
        assert_eq!(index_of("custom", "https://api.deepseek.com/v1").0, last);
        assert_eq!(index_of("commandcode", "").0, 0);
        assert_eq!(id_for_base("https://api.commandcode.ai/provider/v1/"), "commandcode");
        assert_eq!(id_for_base("https://example.com/v1"), CUSTOM);
    }
}
