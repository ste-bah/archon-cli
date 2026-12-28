//! Persist a read-only host-command observation from reverify.

use anyhow::{Result, anyhow};
use archon_workflow::{
    HostCommandRequest, HostCommandResult, RunStatus, WorkflowStore, WorkflowV2CallRecord,
    WorkflowV2HostCall, WorkflowV2HostMethod, WorkflowV2HostOptions, WorkflowV2Result,
    WorkflowV2ResultStore, WorkflowV2Status, task_set_contract::content_digest,
};

use super::gate_assessment;
use crate::command::workflow_host_command_exec::WorkflowHostCommandExecutor;
use crate::command::workflow_host_command_outcome_stamp;

#[cfg(test)]
thread_local! {
    static AFTER_PERSIST: std::cell::RefCell<Option<Box<dyn FnOnce() -> bool>>> = std::cell::RefCell::new(None);
}

#[cfg(test)]
pub(crate) fn set_after_persist_hook(hook: impl FnOnce() -> bool + 'static) {
    AFTER_PERSIST.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
}

pub fn persist_call(
    executor: &dyn WorkflowHostCommandExecutor,
    store: &WorkflowStore,
    v2: &WorkflowV2ResultStore,
    run_id: &str,
    run_dir: &std::path::Path,
    lease: &crate::command::workflow_executor_lease::ExecutionLease,
    generation: u64,
    status: &RunStatus,
    call_id: &str,
    request: HostCommandRequest,
    result: &HostCommandResult,
    stdin: &[u8],
    depends_on: &[String],
) -> Result<serde_json::Value> {
    let accepted = result.reusable();
    let call = WorkflowV2HostCall {
        id: call_id.to_string(),
        method: WorkflowV2HostMethod::HostCommand,
        write_mode: None,
        options: WorkflowV2HostOptions {
            host_command: Some(request),
            ..Default::default()
        },
    };
    let typed = WorkflowV2Result {
        status: if accepted {
            WorkflowV2Status::Accepted
        } else {
            WorkflowV2Status::NeedsReview
        },
        summary: if accepted {
            "reverify gate accepted".to_string()
        } else {
            let (verdict, findings) = gate_assessment(result);
            format!("reverify gate {verdict}: {}", findings.join("; "))
        },
        data: workflow_host_command_outcome_stamp::stamp_host_outcome(
            Some(executor),
            &call,
            serde_json::to_value(result)?,
        )?,
        ..Default::default()
    };
    let stamped_data = typed.data.clone();
    let record = WorkflowV2CallRecord::new(
        run_id,
        call,
        1,
        content_digest(stdin),
        typed,
        depends_on.to_vec(),
    );
    if v2.result_path(call_id).exists() {
        return Err(anyhow!("reverify call record already exists: {call_id}"));
    }
    super::publish::persist_owned_call(
        store, run_id, run_dir, lease, generation, status, v2, &record,
    )?;
    #[cfg(test)]
    let stop = AFTER_PERSIST.with(|slot| {
        if let Some(hook) = slot.borrow_mut().take() {
            hook()
        } else {
            false
        }
    });
    #[cfg(test)]
    if stop {
        return Err(anyhow!(
            "reverify stopped at test crash seam after persisting a call"
        ));
    }
    Ok(stamped_data)
}
