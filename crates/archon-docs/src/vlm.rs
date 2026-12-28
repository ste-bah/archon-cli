use crate::errors::DocsError;
use std::sync::{Arc, RwLock};

#[path = "vlm/anthropic.rs"]
pub mod anthropic;
#[path = "vlm/factory.rs"]
pub mod factory;
#[path = "vlm/gemini.rs"]
pub mod gemini;
#[path = "vlm/mime.rs"]
pub mod mime;
#[path = "vlm/ollama.rs"]
pub mod ollama;
#[path = "vlm/openai_compat.rs"]
pub mod openai_compat;
#[path = "vlm/retry.rs"]
pub mod retry;

pub trait VlmDescriptionProvider: Send + Sync {
    fn describe_image(&self, image_bytes: &[u8], prompt: Option<&str>)
    -> Result<String, DocsError>;
}

pub const IMAGE_DESCRIPTION_PROMPT: &str = r#"You are a precise image describer. Describe what the image shows in 2-4 sentences.
For charts, name the chart type, axes labels, time period, observable patterns, and any annotations.
For diagrams, describe the structure and labelled components.
For photos, describe subject + setting + relevant detail.
Write factually. Do not speculate. Do not add framing language ("This image shows...")."#;

pub const VIDEO_FRAME_PROMPT: &str = "Describe this video frame as evidence. If it contains a chart, identify \
chart type, axes labels, units, time period, legend, visible trend, anomalies \
and annotations. If it contains a diagram, identify labelled components, arrows, \
flow, hierarchy and relationships. If it contains slides, identify title, bullet \
points, equations and visible claims. Do not infer beyond visible evidence. State \
uncertainty when text is unreadable.";

#[derive(Clone, Debug, PartialEq)]
pub struct VlmProviderMetadata {
    pub provider: String,
    pub model: String,
    pub cost_usd: f64,
}

impl VlmProviderMetadata {
    pub fn new(provider: impl Into<String>, model: impl Into<String>, cost_usd: f64) -> Self {
        Self {
            provider: provider.into(),
            model: model.into(),
            cost_usd,
        }
    }
}

#[derive(Clone)]
pub struct RegisteredVlmProvider {
    metadata: VlmProviderMetadata,
    provider: Arc<dyn VlmDescriptionProvider>,
}

impl RegisteredVlmProvider {
    pub fn new(metadata: VlmProviderMetadata, provider: Box<dyn VlmDescriptionProvider>) -> Self {
        Self {
            metadata,
            provider: Arc::from(provider),
        }
    }

    pub fn metadata(&self) -> &VlmProviderMetadata {
        &self.metadata
    }

    pub fn provider(&self) -> Arc<dyn VlmDescriptionProvider> {
        Arc::clone(&self.provider)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct VlmDescription {
    pub text: String,
    pub provider: String,
    pub model: String,
    pub cost_usd: f64,
    pub duration_ms: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum VlmDescriptionOutcome {
    Disabled(String),
    NoProvider,
    Described(VlmDescription),
}

pub fn describe_image_with_policy(
    policy: &archon_policy::EffectivePolicy,
    provider: &dyn VlmDescriptionProvider,
    image_bytes: &[u8],
) -> Result<String, DocsError> {
    let decision = policy.docs_vlm_decision();
    if !decision.allowed {
        return Err(DocsError::VlmPolicyDenied {
            message: decision.reason,
        });
    }
    provider.describe_image(image_bytes, None)
}

static PROVIDER: RwLock<Option<Arc<RegisteredVlmProvider>>> = RwLock::new(None);

pub fn get_provider() -> Option<Arc<dyn VlmDescriptionProvider>> {
    PROVIDER
        .read()
        .ok()
        .and_then(|guard| guard.as_ref().map(|registered| registered.provider()))
}

pub fn get_registered_provider() -> Option<Arc<RegisteredVlmProvider>> {
    PROVIDER.read().ok().and_then(|guard| guard.clone())
}

pub fn set_provider(provider: Box<dyn VlmDescriptionProvider>) {
    let registered =
        RegisteredVlmProvider::new(VlmProviderMetadata::new("test", "mock-vlm", 0.0), provider);
    set_registered_provider(registered);
}

pub fn set_registered_provider(provider: RegisteredVlmProvider) {
    if let Ok(mut guard) = PROVIDER.write() {
        *guard = Some(Arc::new(provider));
    }
}

pub fn clear_provider() {
    if let Ok(mut guard) = PROVIDER.write() {
        *guard = None;
    }
}

pub async fn clear_provider_blocking_safe() {
    if tokio::runtime::Handle::try_current().is_ok() {
        let _ = tokio::task::spawn_blocking(clear_provider).await;
    } else {
        clear_provider();
    }
}

/// The VLM provider of one ingest run, or none. A run held in [`in_run`] describes its images with
/// this one only, whatever another run registers or clears in the process meanwhile.
#[derive(Clone)]
pub struct RunProvider(Option<Arc<RegisteredVlmProvider>>);

impl RunProvider {
    pub fn new(provider: Option<RegisteredVlmProvider>) -> Self {
        Self(provider.map(Arc::new))
    }
}

tokio::task_local! {
    static RUN_PROVIDER: RunProvider;
}

/// Runs `work` with `run` as its VLM provider; with `None`, `work` uses the registered one.
pub async fn in_run<F: std::future::Future>(run: Option<RunProvider>, work: F) -> F::Output {
    match run {
        Some(run) => RUN_PROVIDER.scope(run, work).await,
        None => work.await,
    }
}

/// The provider [`in_run`] set for the current task. A task or thread started from here does not
/// inherit it: read it before the start and hand it over.
pub(crate) fn run_provider() -> Option<RunProvider> {
    RUN_PROVIDER.try_with(Clone::clone).ok()
}

pub fn describe_registered_image(
    policy: &archon_policy::EffectivePolicy,
    image_bytes: &[u8],
    prompt: Option<&str>,
) -> Result<VlmDescriptionOutcome, DocsError> {
    describe_image_in_run(None, policy, image_bytes, prompt)
}

/// [`describe_registered_image`] with the run's provider when there is a run.
pub(crate) fn describe_image_in_run(
    run: Option<RunProvider>,
    policy: &archon_policy::EffectivePolicy,
    image_bytes: &[u8],
    prompt: Option<&str>,
) -> Result<VlmDescriptionOutcome, DocsError> {
    let decision = policy.docs_vlm_decision();
    if !decision.allowed {
        return Ok(VlmDescriptionOutcome::Disabled(decision.reason));
    }
    let registered = match run {
        Some(run) => run.0,
        None => get_registered_provider(),
    };
    let Some(registered) = registered else {
        return Ok(VlmDescriptionOutcome::NoProvider);
    };
    let started = std::time::Instant::now();
    let text = registered.provider.describe_image(image_bytes, prompt)?;
    let metadata = registered.metadata();
    Ok(VlmDescriptionOutcome::Described(VlmDescription {
        text,
        provider: metadata.provider.clone(),
        model: metadata.model.clone(),
        cost_usd: metadata.cost_usd,
        duration_ms: started.elapsed().as_millis().try_into().unwrap_or(u64::MAX),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockVlm;

    impl VlmDescriptionProvider for MockVlm {
        fn describe_image(
            &self,
            image_bytes: &[u8],
            _prompt: Option<&str>,
        ) -> Result<String, DocsError> {
            Ok(format!("{} bytes described", image_bytes.len()))
        }
    }

    struct PromptRecordingVlm {
        prompt: std::sync::Mutex<Option<Option<String>>>,
    }

    impl PromptRecordingVlm {
        fn new() -> Self {
            Self {
                prompt: std::sync::Mutex::new(None),
            }
        }

        fn recorded_prompt(&self) -> Option<Option<String>> {
            self.prompt
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone()
        }
    }

    impl VlmDescriptionProvider for PromptRecordingVlm {
        fn describe_image(
            &self,
            _image_bytes: &[u8],
            prompt: Option<&str>,
        ) -> Result<String, DocsError> {
            *self
                .prompt
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(prompt.map(str::to_owned));
            Ok("recorded".into())
        }
    }

    #[test]
    fn video_frame_prompt_mentions_chart_diagram_and_slide() {
        assert!(VIDEO_FRAME_PROMPT.contains("chart"));
        assert!(VIDEO_FRAME_PROMPT.contains("diagram"));
        assert!(VIDEO_FRAME_PROMPT.contains("slide"));
    }

    #[test]
    fn describe_image_with_policy_passes_no_prompt_override() {
        let mut policy = archon_policy::EffectivePolicy::default();
        policy.docs.vlm.enabled = true;
        policy.docs.vlm.mode = "local".into();
        policy.docs.vlm.provider = "ollama".into();
        policy.workers.vlm = "allow-local".into();
        let provider = PromptRecordingVlm::new();

        let description = describe_image_with_policy(&policy, &provider, b"image").unwrap();

        assert_eq!(description, "recorded");
        assert_eq!(provider.recorded_prompt(), Some(None));
    }

    #[test]
    fn vlm_denied_by_default_policy() {
        let policy = archon_policy::EffectivePolicy::default();
        let err = describe_image_with_policy(&policy, &MockVlm, b"image").unwrap_err();
        assert!(matches!(err, DocsError::VlmPolicyDenied { .. }));
    }

    #[test]
    fn vlm_allowed_when_local_policy_enabled() {
        let mut policy = archon_policy::EffectivePolicy::default();
        policy.docs.vlm.enabled = true;
        policy.docs.vlm.mode = "local".into();
        policy.docs.vlm.provider = "ollama".into();
        policy.workers.vlm = "allow-local".into();
        let description = describe_image_with_policy(&policy, &MockVlm, b"image").unwrap();
        assert_eq!(description, "5 bytes described");
    }

    #[tokio::test]
    #[serial_test::serial(docs_global_state)]
    async fn blocking_safe_clear_removes_registered_provider() {
        clear_provider();
        set_provider(Box::new(MockVlm));

        clear_provider_blocking_safe().await;

        assert!(get_registered_provider().is_none());
    }
}
