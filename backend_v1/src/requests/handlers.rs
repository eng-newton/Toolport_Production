use axum::{extract::{State, Path}, Json};
use chrono::Utc;
use serde_json::{json, Value};
use sqlx::Row;
use std::fs;
use std::sync::Mutex;

use crate::{
    auth::middleware::AuthUser,
    errors::{AppError, Result},
    state::AppState,
    requests::models::{PendingRequest, SubStudentRequest},
};

static FILE_LOCK: Mutex<()> = Mutex::new(());

fn get_pending() -> Vec<PendingRequest> {
    let _l = FILE_LOCK.lock().unwrap();
    if let Ok(data) = fs::read_to_string("pending_requests.json") {
        serde_json::from_str(&data).unwrap_or_default()
    } else {
        Vec::new()
    }
}

fn save_pending(reqs: &Vec<PendingRequest>) {
    let _l = FILE_LOCK.lock().unwrap();
    if let Ok(data) = serde_json::to_string_pretty(reqs) {
        let _ = fs::write("pending_requests.json", data);
    }
}

/// Admin can view pending requests merged with delegations
pub fn merge_with_db(db_delegations: &mut Vec<Value>) {
    let pending = get_pending();
    for p in pending {
        db_delegations.push(json!(p));
    }
}

/// Student creates a request (no JWT required, or maybe required... let's just use open for the QR portal)
pub async fn create_student_request(
    State(state): State<AppState>,
    Json(body): Json<SubStudentRequest>,
) -> Result<Json<Value>> {
    if body.quantity <= 0 { return Err(AppError::Validation("Quantity must be >= 1".into())); }

    // Check student banned status
    let stu = sqlx::query("SELECT name, account_status::text AS account_status FROM students WHERE student_id=$1")
        .bind(&body.student_id).fetch_optional(&state.db).await?
        .ok_or_else(|| AppError::Validation("Student ID not found".into()))?;
    
    if stu.try_get::<String,_>("account_status")?.as_str() == "Banned" {
        return Err(AppError::StudentBanned);
    }
    let student_name: String = stu.try_get("name")?;

    // Check tool properties
    let tool = sqlx::query("SELECT name, quantity, issued_qty FROM tools WHERE id=$1")
        .bind(body.tool_id).fetch_optional(&state.db).await?
        .ok_or_else(|| AppError::Validation("Tool ID not found".into()))?;
    
    let t_qty: i32 = tool.try_get("quantity")?;
    let t_iss: i32 = tool.try_get("issued_qty")?;
    if (t_qty - t_iss) < body.quantity { return Err(AppError::InsufficientStock); }
    let tool_name: String = tool.try_get("name")?;

    let mut pending = get_pending();
    let new_id = pending.iter().map(|p| p.id).max().unwrap_or(900000) + 1;
    let new_req = PendingRequest {
        id: new_id,
        tool_id: body.tool_id,
        tool_name,
        quantity: body.quantity,
        student_id: body.student_id,
        student_name,
        lecturer_id: body.lecturer_id,
        expected_return: body.expected_return,
        condition_before: body.condition_before,
        status: "Pending".to_string(),
        date_issued: Utc::now().date_naive(),
        created_at: Utc::now(),
    };
    pending.push(new_req.clone());
    save_pending(&pending);

    Ok(Json(json!({ "message": "Request submitted successfully", "request": new_req })))
}

/// Admin Action: Approve
pub async fn approve_request(
    _auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<i32>,
) -> Result<Json<Value>> {
    let mut pending = get_pending();
    let Some(idx) = pending.iter().position(|p| p.id == id) else {
        return Err(AppError::NotFound);
    };
    let req = pending.remove(idx);

    // Call the original issue logic (reuse the CreateDelegationRequest structure implicitly)
    // We just execute it here manually since we have all data.
    let mut tx = state.db.begin().await?;

    let tool = sqlx::query("SELECT quantity, issued_qty, is_consumable, low_stock_threshold FROM tools WHERE id=$1 FOR UPDATE")
        .bind(req.tool_id).fetch_optional(&mut *tx).await?.ok_or(AppError::NotFound)?;

    let t_qty: i32 = tool.try_get("quantity")?;
    let t_iss: i32 = tool.try_get("issued_qty")?;
    let t_cons: bool = tool.try_get("is_consumable")?;
    let t_thr: i32 = tool.try_get("low_stock_threshold")?;

    if (t_qty - t_iss) < req.quantity { return Err(AppError::InsufficientStock); }

    let new_issued = if t_cons {
        sqlx::query("UPDATE tools SET quantity=quantity-$1 WHERE id=$2")
            .bind(req.quantity).bind(req.tool_id).execute(&mut *tx).await?;
        t_iss
    } else {
        sqlx::query("UPDATE tools SET issued_qty=issued_qty+$1 WHERE id=$2")
            .bind(req.quantity).bind(req.tool_id).execute(&mut *tx).await?;
        t_iss + req.quantity
    };
    let new_qty = if t_cons { t_qty - req.quantity } else { t_qty };
    let new_status = crate::tools::handlers::compute_status(new_qty, new_issued, t_thr);
    sqlx::query("UPDATE tools SET status=$1::tool_status WHERE id=$2")
        .bind(new_status).bind(req.tool_id).execute(&mut *tx).await?;

    sqlx::query(
        r#"INSERT INTO delegations
               (tool_id,quantity,lecturer_id,student_id,expected_return,
                condition_before,is_inter_departmental)
           VALUES ($1,$2,$3,$4,$5,$6::condition_grade,$7)"#
    )
    .bind(req.tool_id).bind(req.quantity).bind(req.lecturer_id.unwrap_or(1)).bind(&req.student_id)
    .bind(req.expected_return).bind(&req.condition_before).bind(false)
    .execute(&mut *tx).await?;

    tx.commit().await?;
    save_pending(&pending); // save only after transation success
    
    Ok(Json(json!({ "message": "Request Approved and Issued", "status": "Issued" })))
}

/// Admin Action: Reject
pub async fn reject_request(
    _auth: AuthUser,
    State(_state): State<AppState>,
    Path(id): Path<i32>,
) -> Result<Json<Value>> {
    let mut pending = get_pending();
    let Some(idx) = pending.iter().position(|p| p.id == id) else {
        return Err(AppError::NotFound);
    };
    let mut req = pending.remove(idx);
    req.status = "Rejected".to_string();
    pending.push(req);
    save_pending(&pending);
    Ok(Json(json!({ "message": "Request Rejected", "status": "Rejected" })))
}

/// Admin Action: Send Email Reminder
pub async fn remind_tool(
    _auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<i32>,
) -> Result<Json<Value>> {
    let del = sqlx::query(
        "SELECT d.id, t.name AS tool_name, s.name AS student_name, s.email, d.status::text AS status
         FROM delegations d
         JOIN tools t ON d.tool_id = t.id
         JOIN students s ON d.student_id = s.student_id
         WHERE d.id=$1"
    ).bind(id).fetch_optional(&state.db).await?.ok_or(AppError::NotFound)?;

    let email: String = del.try_get("email")?;
    let student_name: String = del.try_get("student_name")?;
    let tool_name: String = del.try_get("tool_name")?;

    let message = format!("Dear {}, you have lost the tool '{}'. Please ensure to replace or pay for it immediately or face penalties. Email sent to {}", student_name, tool_name, email);
    
    tracing::info!(">>> SIMULATED EMAIL SUBMISSION <<<\nTO: {}\nSUBJECT: Lost Tool Payment Reminder\nBODY: {}\n==================================", email, message);

    Ok(Json(json!({ "message": "Email Reminder Sent Successfully", "email": email })))
}
