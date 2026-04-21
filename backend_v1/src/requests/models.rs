use chrono::{NaiveDate, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PendingRequest {
    pub id: i32,
    pub tool_id: i32,
    pub tool_name: String,
    pub quantity: i32,
    pub student_id: String,
    pub student_name: String,
    pub lecturer_id: Option<i32>,
    pub expected_return: NaiveDate,
    pub condition_before: String,
    pub status: String,
    pub date_issued: NaiveDate,
    pub created_at: chrono::DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubStudentRequest {
    pub tool_id: i32,
    pub quantity: i32,
    pub lecturer_id: Option<i32>,
    pub student_id: String,
    pub expected_return: NaiveDate,
    pub condition_before: String,
}
