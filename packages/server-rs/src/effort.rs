//! One stable wire ID per notch on the BloodCode reasoning slider.
//! These are per-call ceilings, never a guarantee of hidden reasoning tokens.
use super::*;
use inference::Entry;
use opencode_ai::{ReasoningEffort, TextRequest};

pub const LEVELS: [&str; 5] = ["light", "medium", "high", "very-high", "ultra"];

#[derive(Clone, Copy)]
pub struct Effort(usize);

impl Effort {
    pub fn parse(v: &V) -> Result<Self> {
        let id = match v {
            V::Null => "medium",
            V::String(s) => match s.as_str() {
                "" | "default" => "medium",
                id => id,
            },
            _ => bail!("Invalid reasoning level"),
        };
        LEVELS
            .iter()
            .position(|&k| k == id)
            .map(Self)
            .context("Unknown reasoning level")
    }
    pub fn for_model(model: &V) -> Self {
        // Old sessions may still have a provider-specific variant.
        Self::parse(&model["variant"]).unwrap_or(Self(1))
    }
    pub fn id(self) -> &'static str {
        LEVELS[self.0]
    }
    pub fn limit(self) -> u64 {
        #[cfg(any(target_os = "macos", feature = "blood-core"))]
        return crate::blood::budget(self.0);
        #[cfg(not(any(target_os = "macos", feature = "blood-core")))]
        [1024, 2048, 3072, 3584, 4096][self.0]
    }
    pub fn thinking(self, automatic: bool) -> bool {
        #[cfg(any(target_os = "macos", feature = "blood-core"))]
        return crate::blood::think(self.0, automatic);
        #[cfg(not(any(target_os = "macos", feature = "blood-core")))]
        match self.0 {
            0 => false,
            1 => automatic,
            _ => true,
        }
    }
    pub fn guidance(self) -> &'static str {
        match self.0 {
            0 => " Use a direct approach and check the essential result.",
            1 => " Check the main assumptions and verify the result.",
            2 => " Check the relevant dependencies, failure modes and edge cases before answering.",
            3 => " Compare plausible approaches, validate constraints and check for regressions.",
            _ => {
                " Examine cross-component effects, challenge assumptions and independently verify important conclusions. Keep the final answer focused."
            }
        }
    }
    pub fn configure(self, req: &mut TextRequest, e: &Entry, auto: bool, cap: u64) {
        req.max_tokens = Some(self.limit().min(cap));
        if harness::active(e) && e.model.to_lowercase().contains("qwen") {
            req.http.body =
                Some(json!({"chat_template_kwargs":{"enable_thinking":self.thinking(auto)}}));
        }
        // Don't send unsupported reasoning parameters to generic compatible endpoints.
        if e.provider == "openai" && e.base.is_none() && e.model.starts_with("gpt-5") {
            req.reasoning = Some(match self.0 {
                0 => ReasoningEffort::Low,
                1 => ReasoningEffort::Medium,
                _ => ReasoningEffort::High,
            });
        }
    }
}
