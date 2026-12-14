//! 设置 › AI 配置 的供应商预设: one OpenAI-compatible endpoint per provider, so
//! the endpoint and model can be picked instead of typed. Every entry stays
//! editable afterwards; the last one is 自定义 (nothing filled in).

use crate::settings::tr;

pub struct Provider {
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
            name: tr("OpenAI", "OpenAI"),
            base: "https://api.openai.com/v1",
            models: &["gpt-4o-mini", "gpt-4o", "gpt-4.1", "o4-mini"],
        },
        Provider {
            name: tr("DeepSeek 深度求索", "DeepSeek"),
            base: "https://api.deepseek.com/v1",
            models: &["deepseek-chat", "deepseek-reasoner"],
        },
        Provider {
            name: tr("月之暗面 Kimi", "Moonshot Kimi"),
            base: "https://api.moonshot.cn/v1",
            models: &["moonshot-v1-8k", "moonshot-v1-32k", "moonshot-v1-128k"],
        },
        Provider {
            name: tr("智谱 GLM", "Zhipu GLM"),
            base: "https://open.bigmodel.cn/api/paas/v4",
            models: &["glm-4-flash", "glm-4-air", "glm-4-plus"],
        },
        Provider {
            name: tr("通义千问", "Alibaba Qwen"),
            base: "https://dashscope.aliyuncs.com/compatible-mode/v1",
            models: &["qwen-plus", "qwen-turbo", "qwen-max"],
        },
        Provider {
            name: tr("硅基流动", "SiliconFlow"),
            base: "https://api.siliconflow.cn/v1",
            models: &["deepseek-ai/DeepSeek-V3", "Qwen/Qwen2.5-7B-Instruct"],
        },
        Provider {
            name: tr("火山方舟", "Volcengine Ark"),
            base: "https://ark.cn-beijing.volces.com/api/v3",
            // 方舟's model is the endpoint id you created in its console.
            models: &["doubao-pro-32k"],
        },
        Provider {
            name: tr("OpenRouter", "OpenRouter"),
            base: "https://openrouter.ai/api/v1",
            models: &["openai/gpt-4o-mini", "anthropic/claude-3.5-sonnet", "google/gemini-2.0-flash-001"],
        },
        Provider {
            name: tr("Groq", "Groq"),
            base: "https://api.groq.com/openai/v1",
            models: &["llama-3.3-70b-versatile", "llama-3.1-8b-instant"],
        },
        Provider {
            name: tr("Ollama（本地）", "Ollama (local)"),
            base: "http://127.0.0.1:11434/v1",
            models: &["llama3.1", "qwen2.5", "deepseek-r1"],
        },
        Provider {
            name: tr("LM Studio（本地）", "LM Studio (local)"),
            base: "http://127.0.0.1:1234/v1",
            models: &["local-model"],
        },
        Provider { name: tr("自定义", "Custom"), base: "", models: &[] },
    ]
}

/// The provider a saved endpoint belongs to, if it is one of the presets.
pub fn by_base(base: &str) -> Option<Provider> {
    let base = base.trim().trim_end_matches('/');
    if base.is_empty() { return None }
    all().into_iter().find(|p| !p.base.is_empty() && p.base.trim_end_matches('/') == base)
}

/// The index of the dropdown entry for `base`: the match, else 自定义 (last).
pub fn index_of(base: &str) -> (usize, bool) {
    let list = all();
    match list.iter().position(|p| !p.base.is_empty() && p.base.trim_end_matches('/') == base.trim().trim_end_matches('/')) {
        Some(i) => (i, true),
        None => (list.len() - 1, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every preset has an absolute endpoint, the ids are unique, and 自定义 is
    /// last so `index_of`'s fallback lands on it.
    #[test]
    fn presets_are_well_formed() {
        let list = all();
        assert!(list.len() > 5);
        assert!(list.last().unwrap().base.is_empty(), "自定义 is the fallback entry");
        for p in &list[..list.len() - 1] {
            assert!(p.base.starts_with("http://") || p.base.starts_with("https://"), "{} has a URL", p.name);
            assert!(!p.models.is_empty(), "{} offers a model", p.name);
            assert!(!p.base.ends_with('/'), "{} has no trailing slash", p.name);
        }
        let mut bases: Vec<&str> = list.iter().map(|p| p.base).filter(|b| !b.is_empty()).collect();
        let n = bases.len();
        bases.sort_unstable();
        bases.dedup();
        assert_eq!(bases.len(), n, "endpoints are unique");

        let (i, known) = index_of("https://api.deepseek.com/v1/");
        assert!(known);
        assert_eq!(list[i].base, "https://api.deepseek.com/v1");
        let (i, known) = index_of("https://example.com/v1");
        assert!(!known);
        assert_eq!(i, list.len() - 1);
    }
}
