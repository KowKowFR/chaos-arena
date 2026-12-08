//! Queries on the `tool_calls` table: every call the referee ruled on, and
//! what the allowed ones returned.

use common::{
    RefusalReason, RoundId, Side, ToolCall, ToolCallId, ToolKind, ToolName, ToolResult, ToolVerdict,
};
use serde_json::{Map, Value};
use sqlx::postgres::PgRow;
use sqlx::types::{Json, Uuid};
use sqlx::{PgExecutor, Row};

use super::{diagnoses, from_stored, parse_name, DbError};

const ALLOWED: &str = "allowed";
const REFUSED: &str = "refused";

/// Stores a tool call with its verdict, allowed or refused.
///
/// The category of the tool ([`ToolName::kind`]) is stored next to its name,
/// so SQL can count the actions of a round without knowing the catalogue.
pub async fn insert(
    db: impl PgExecutor<'_>,
    round_id: RoundId,
    call: &ToolCall,
) -> Result<(), DbError> {
    let (verdict, reason, message) = match &call.verdict {
        ToolVerdict::Allowed => (ALLOWED, None, None),
        ToolVerdict::Refused { reason, message } => {
            (REFUSED, Some(reason.as_str()), Some(message.as_str()))
        }
    };

    sqlx::query(
        "INSERT INTO tool_calls \
             (id, round_id, side, tool, kind, args, verdict, refusal_reason, \
              refusal_message) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(call.id.0)
    .bind(round_id.0)
    .bind(call.side.as_str())
    .bind(call.tool.as_str())
    .bind(call.tool.kind().map(ToolKind::as_str))
    .bind(Json(&call.args))
    .bind(verdict)
    .bind(reason)
    .bind(message)
    .execute(db)
    .await?;
    Ok(())
}

/// Returns a tool call, or `None` when it does not exist.
pub async fn find(db: impl PgExecutor<'_>, id: ToolCallId) -> Result<Option<ToolCall>, DbError> {
    let row = sqlx::query(
        "SELECT id, side, tool, args, verdict, refusal_reason, refusal_message \
         FROM tool_calls WHERE id = $1",
    )
    .bind(id.0)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(call_from_row).transpose()
}

/// Stores what an allowed tool call returned and, for a `declare` call, the
/// graded diagnosis it carries, in one statement.
///
/// Returns `false`, and writes nothing, when the call does not exist or
/// already has a result: a call gets exactly one result.
///
/// Fails with the constraint `tool_calls_result_check` when the call was
/// refused, and with a constraint of `diagnoses` when the diagnosis breaks a
/// rule of that table (`diagnoses_pkey`: the attempt number is already taken
/// in the round).
pub async fn record_result(db: impl PgExecutor<'_>, result: &ToolResult) -> Result<bool, DbError> {
    let graded = result.diagnosis.as_ref();

    let recorded: i64 = sqlx::query_scalar(
        "WITH completed AS ( \
             UPDATE tool_calls \
             SET output = $2, is_error = $3, completed_at = now() \
             WHERE id = $1 AND completed_at IS NULL \
             RETURNING id, round_id \
         ), graded AS ( \
             INSERT INTO diagnoses \
                 (tool_call_id, round_id, service, kind, outcome, attempt, attempts_left) \
             SELECT id, round_id, $4, $5, $6, $7, $8 \
             FROM completed \
             WHERE $7::smallint IS NOT NULL \
             RETURNING 1 \
         ) \
         SELECT count(*) FROM completed",
    )
    .bind(result.call_id.0)
    .bind(&result.output)
    .bind(result.is_error)
    .bind(graded.map(|graded| graded.diagnosis.service.as_str()))
    .bind(graded.map(|graded| graded.diagnosis.kind.as_str()))
    .bind(graded.map(|graded| graded.outcome.as_str()))
    .bind(graded.map(|graded| i16::from(graded.attempt)))
    .bind(graded.map(|graded| i16::from(graded.attempts_left)))
    .fetch_one(db)
    .await?;
    Ok(recorded > 0)
}

/// Refuses a call that was stored as allowed and has not returned.
///
/// The tools endpoint stores an allowed call before it runs it, and a tool
/// can still refuse the call from what it reads (`logs` of a pod that does
/// not exist): the verdict becomes `refused`, with its reason and message,
/// before anything is published.
///
/// Returns `false`, and writes nothing, when the call does not exist, is
/// refused already or has a result.
pub async fn refuse(
    db: impl PgExecutor<'_>,
    id: ToolCallId,
    reason: RefusalReason,
    message: &str,
) -> Result<bool, DbError> {
    let refused = sqlx::query(
        "UPDATE tool_calls \
         SET verdict = $2, refusal_reason = $3, refusal_message = $4 \
         WHERE id = $1 AND verdict = $5 AND completed_at IS NULL",
    )
    .bind(id.0)
    .bind(REFUSED)
    .bind(reason.as_str())
    .bind(message)
    .bind(ALLOWED)
    .execute(db)
    .await?;
    Ok(refused.rows_affected() > 0)
}

/// Returns the result of a tool call, or `None` when the call does not exist
/// or has not returned.
pub async fn find_result(
    db: impl PgExecutor<'_>,
    call_id: ToolCallId,
) -> Result<Option<ToolResult>, DbError> {
    let row = sqlx::query(
        "SELECT c.id, c.output, c.is_error, \
                d.service, d.kind, d.outcome, d.attempt, d.attempts_left \
         FROM tool_calls c \
         LEFT JOIN diagnoses d ON d.tool_call_id = c.id \
         WHERE c.id = $1 AND c.completed_at IS NOT NULL",
    )
    .bind(call_id.0)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(result_from_row).transpose()
}

/// What a side has used of its budget in a round, as the contract counts it
/// (`docs/agent-api.md`, "Guardrails").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Used {
    /// Every call the referee ruled on, allowed or refused, except those
    /// refused because the call budget was spent.
    pub calls: u32,
    /// Action tools that were allowed.
    pub actions: u32,
}

/// Counts what `side` has used in `round`.
pub async fn used(db: impl PgExecutor<'_>, round: RoundId, side: Side) -> Result<Used, DbError> {
    let row = sqlx::query(
        "SELECT \
             count(*) FILTER (WHERE refusal_reason IS DISTINCT FROM 'call_budget_exhausted') \
                 AS calls, \
             count(*) FILTER (WHERE kind = 'action' AND verdict = 'allowed') AS actions \
         FROM tool_calls WHERE round_id = $1 AND side = $2",
    )
    .bind(round.0)
    .bind(side.as_str())
    .fetch_one(db)
    .await?;

    Ok(Used {
        calls: from_stored("calls", row.try_get::<i64, _>("calls")?)?,
        actions: from_stored("actions", row.try_get::<i64, _>("actions")?)?,
    })
}

/// Marks the calls of `ids` that belong to `round` as useless actions, the
/// way the scoring counted them (migration `0003`), in the transaction that
/// finishes the round. Returns how many calls were marked.
///
/// Only an allowed action can be useless (`tool_calls_useless_check`).
pub async fn mark_useless(
    db: impl PgExecutor<'_>,
    round: RoundId,
    ids: &[ToolCallId],
) -> Result<u64, DbError> {
    let ids: Vec<Uuid> = ids.iter().map(|id| id.0).collect();
    let updated =
        sqlx::query("UPDATE tool_calls SET useless = true WHERE round_id = $1 AND id = ANY($2)")
            .bind(round.0)
            .bind(ids)
            .execute(db)
            .await?;
    Ok(updated.rows_affected())
}

/// The calls of a round the scoring counted as useless actions, in the order
/// they were made.
pub async fn useless_of_round(
    db: impl PgExecutor<'_>,
    round: RoundId,
) -> Result<Vec<ToolCallId>, DbError> {
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM tool_calls WHERE round_id = $1 AND useless ORDER BY called_at, id",
    )
    .bind(round.0)
    .fetch_all(db)
    .await?;
    Ok(ids.into_iter().map(ToolCallId).collect())
}

fn call_from_row(row: &PgRow) -> Result<ToolCall, DbError> {
    let Json(args): Json<Map<String, Value>> = row.try_get("args")?;

    Ok(ToolCall {
        id: ToolCallId(row.try_get::<Uuid, _>("id")?),
        side: parse_name("tool_calls.side", row.try_get("side")?)?,
        tool: ToolName::from(row.try_get::<String, _>("tool")?),
        args,
        verdict: verdict_from_row(row)?,
    })
}

fn verdict_from_row(row: &PgRow) -> Result<ToolVerdict, DbError> {
    let verdict: &str = row.try_get("verdict")?;
    let reason: Option<&str> = row.try_get("refusal_reason")?;
    let message: Option<String> = row.try_get("refusal_message")?;

    match (verdict, reason, message) {
        (ALLOWED, None, None) => Ok(ToolVerdict::Allowed),
        (REFUSED, Some(reason), Some(message)) => Ok(ToolVerdict::Refused {
            reason: parse_name::<RefusalReason>("tool_calls.refusal_reason", reason)?,
            message,
        }),
        _ => Err(DbError::InvalidStoredValue {
            column: "tool_calls.verdict",
            reason: format!("`{verdict}` does not match the refusal columns"),
        }),
    }
}

fn result_from_row(row: &PgRow) -> Result<ToolResult, DbError> {
    // The columns of `diagnoses` are NULL for a call that carries no diagnosis.
    let attempt: Option<i16> = row.try_get("attempt")?;

    Ok(ToolResult {
        call_id: ToolCallId(row.try_get::<Uuid, _>("id")?),
        output: row.try_get("output")?,
        is_error: row.try_get("is_error")?,
        diagnosis: attempt.map(|_| diagnoses::from_row(row)).transpose()?,
    })
}
