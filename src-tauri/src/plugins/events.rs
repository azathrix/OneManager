use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
pub struct TaskResult {
    pub success: bool,
    pub retryable: bool,
    pub message: String,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum Progress {
    Message(String),
    Step {
        id: String,
        status: StepStatus,
        message: String,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StepStatus {
    Running,
    Success,
    Failed,
    Cancelled,
    Interrupted,
    Unknown,
    Skipped,
}
