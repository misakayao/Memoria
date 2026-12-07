//! L0 本地工程事件模型。

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EventType {
    SessionStarted,
    PromptSubmitted,
    MemoryInjected,
    ToolInvoked,
    ToolCompleted,
    FileChanged,
    TestExecuted,
    TestCompleted,
    CodeAccepted,
    CodeReverted,
    PRReviewed,
    DTSResolved,
    SessionEnded,
}

impl EventType {
    pub const ALL: [EventType; 13] = [
        EventType::SessionStarted,
        EventType::PromptSubmitted,
        EventType::MemoryInjected,
        EventType::ToolInvoked,
        EventType::ToolCompleted,
        EventType::FileChanged,
        EventType::TestExecuted,
        EventType::TestCompleted,
        EventType::CodeAccepted,
        EventType::CodeReverted,
        EventType::PRReviewed,
        EventType::DTSResolved,
        EventType::SessionEnded,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            EventType::SessionStarted => "SessionStarted",
            EventType::PromptSubmitted => "PromptSubmitted",
            EventType::MemoryInjected => "MemoryInjected",
            EventType::ToolInvoked => "ToolInvoked",
            EventType::ToolCompleted => "ToolCompleted",
            EventType::FileChanged => "FileChanged",
            EventType::TestExecuted => "TestExecuted",
            EventType::TestCompleted => "TestCompleted",
            EventType::CodeAccepted => "CodeAccepted",
            EventType::CodeReverted => "CodeReverted",
            EventType::PRReviewed => "PRReviewed",
            EventType::DTSResolved => "DTSResolved",
            EventType::SessionEnded => "SessionEnded",
        }
    }
}

impl FromStr for EventType {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        EventType::ALL
            .into_iter()
            .find(|v| v.as_str().eq_ignore_ascii_case(s.trim()))
            .ok_or_else(|| format!("unknown event type: {s}"))
    }
}

/// 统一 Agent 事件结构（与设计文档 5.2 对齐）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentEvent {
    pub event_id: String,
    pub user_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_id: Option<String>,
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    pub agent_type: String,
    pub event_type: EventType,
    pub timestamp: DateTime<Utc>,
    #[serde(default)]
    pub payload: serde_json::Value,
}

impl AgentEvent {
    pub fn payload_str(&self, key: &str) -> Option<&str> {
        self.payload.get(key).and_then(|v| v.as_str())
    }

    /// 结果状态：`PASS` / `FAIL` / exitCode。
    pub fn outcome_passed(&self) -> Option<bool> {
        if let Some(s) = self.payload_str("status").or_else(|| self.payload_str("result")) {
            let s = s.to_ascii_uppercase();
            if s == "PASS" || s == "SUCCESS" || s == "OK" {
                return Some(true);
            }
            if s == "FAIL" || s == "FAILED" || s == "ERROR" {
                return Some(false);
            }
        }
        if let Some(code) = self.payload.get("exitCode").and_then(|v| v.as_i64()) {
            return Some(code == 0);
        }
        if let Some(b) = self.payload.get("success").and_then(|v| v.as_bool()) {
            return Some(b);
        }
        None
    }
}
