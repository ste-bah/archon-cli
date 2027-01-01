//! The loader's side of the workspace approval (`crate::workspace`): a project folder's policy
//! file that the user has not approved as it is chooses no program, provider or Marker service.

use std::path::Path;

use super::RawPolicyRoot;

/// Whether the project folder's policy file, with this text, is the one the user approved for
/// `workspace_dir` (`archon trust add`).
pub(super) fn trust_of(workspace_dir: &Path) -> impl Fn(&str) -> bool + '_ {
    move |raw| crate::workspace::docs_allowed(workspace_dir, raw)
}

impl RawPolicyRoot {
    /// What a project folder that is not approved may not set.
    pub(super) fn restrict_workspace(&mut self) {
        // Both the legacy and current VLM blocks can select a provider.
        self.vlm = None;
        if let Some(policy) = &mut self.policy {
            if let Some(docs) = &mut policy.docs {
                docs.restrict_workspace();
            }
            if let Some(network) = &mut policy.network {
                network.allow_cloud_vlm = network.allow_cloud_vlm.filter(|v| !v);
            }
            if let Some(workers) = &mut policy.workers {
                workers.vlm = workers.vlm.take().filter(|v| v == "deny");
            }
            if let Some(downloader) = policy.video.as_mut().and_then(|v| v.downloader_mut()) {
                *downloader = None;
            }
        }
    }
}
