// SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
// SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
// SPDX-FileCopyrightText: Copyright Contributors to the Serv8:Supplier
// SPDX-License-Identifier: Apache-2.0

//! HTTP surface for Serv8:Supplier (`DESIGN.md` section 4).

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use utoipa::ToSchema;
use uuid::Uuid;

use serv8::supplier::contracts::{events, Sentiment};

use crate::store;

/// Shared handler state.
#[derive(Clone)]
pub struct AppState {
    /// The capped pool, owned by the shell.
    pub pool: PgPool,
    /// The ShellConfig, needed for token verification.
    pub shell_config: Arc<sentin8::shell::ShellConfig>,
    /// Workload registry for the certificate-first path.
    pub workload_registry: sentin8::auth::workload_registry::WorkloadMap,
    /// The Shield policy engine.
    pub policy: Arc<sentin8::shield::PolicyEngine>,
    /// The shared policy admin surface.
    pub admin: sentin8::shield::admin::SharedAdminState,
}

impl sentin8::shield::admin::HasPolicyAdmin for AppState {
    fn policy_admin(&self) -> &sentin8::shield::admin::SharedAdminState {
        &self.admin
    }
}

/// Standard database error mapping - never leaks SQL internals.
pub(crate) fn err_db<E: std::fmt::Display>(e: E) -> (StatusCode, String) {
    // The cause is logged, not discarded: a swallowed error turned every
    // storage failure into an opaque 500 and made the defect invisible in the
    // service log. The response body stays generic; the operator keeps the
    // reason.
    tracing::error!(error = %e, "database error");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "database error".to_string(),
    )
}

/// Liveness probe.
#[utoipa::path(get, path = "/v1/health", tag = "health",
    responses((status = 200, description = "Service is alive")))]
pub async fn health() -> Json<serde_json::Value> {
    // Report the build identity so captain's VERSION column is
    // populated and an operator can verify WHICH binary runs
    // (sentin8-build-info README §2). `id()` is version+git-hash;
    // `build_hash()` is the raw hash captain collapses against.
    Json(serde_json::json!({
        "status": "ok",
        "service": "serv8:supplier",
        "version": sentin8::build_info::id(),
        "build": sentin8::build_info::build_hash(),
    }))
}

/// A supplier as the API exposes it.
#[derive(Debug, Serialize, ToSchema)]
pub struct SupplierView {
    /// The supplier.
    pub id: Uuid,
    /// Its name.
    pub name: String,
    /// `active`, `suspended` or `retired`.
    pub state: String,
    /// How it is reached.
    pub support_channel: String,
    /// Whether a credential reference is configured.
    pub has_credential: bool,
}

/// List suppliers. The credential is reported as a boolean: its reference and
/// its value never leave the secret plane through this surface.
#[utoipa::path(get, path = "/v1/suppliers", tag = "suppliers",
    responses((status = 200, description = "Suppliers")),
    security(("serv8:supplier:vendor:read" = [])))]
pub async fn list_suppliers(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<SupplierView>>, (StatusCode, String)> {
    let a =
        crate::auth::verify_cert_or_token(&state.workload_registry, &state.shell_config, &headers)
            .await?;
    let env_id = crate::auth::require_request_env(&headers, &a)?;
    crate::policy::require(
        &state.policy,
        &a,
        &headers,
        sentin8::shield::EvalTarget::new("serv8:supplier:vendor:read"),
    )
    .await?;

        // A transaction is REQUIRED: `set_tenant_context` sets the RLS context with
    // `set_config(..., true)` - transaction-local - so on an autocommit pooled
    // connection the context evaporates before the first statement and every
    // write violates row-level security.
    let mut conn = state.pool.begin().await.map_err(err_db)?;
    store::set_tenant_context(&mut conn, env_id, &a)
        .await
        .map_err(err_db)?;
    let rows = sqlx::query_as::<_, (Uuid, String, String, String, Option<String>)>(
        "SELECT id, name, state, support_channel, credential_ref FROM supplier.suppliers WHERE env_id = $1 ORDER BY name",
    )
    .bind(env_id)
    .fetch_all(&mut *conn)
    .await
    .map_err(err_db)?;

    conn.commit().await.map_err(err_db)?;
    Ok(Json(
        rows.into_iter()
            .map(
                |(id, name, state, support_channel, credential_ref)| SupplierView {
                    id,
                    name,
                    state,
                    support_channel,
                    has_credential: credential_ref.is_some(),
                },
            )
            .collect(),
    ))
}

/// The body for registering a supplier.
#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateSupplierBody {
    /// Its name.
    pub name: String,
    /// `api`, `email` or `portal`.
    pub support_channel: String,
    /// The support address or API base.
    pub support_ref: Option<String>,
    /// A reference into the secret plane. Never the credential itself.
    pub credential_ref: Option<String>,
}

/// Register a supplier.
#[utoipa::path(post, path = "/v1/suppliers", tag = "suppliers",
    request_body = CreateSupplierBody,
    responses(
        (status = 201, description = "Registered"),
        (status = 400, description = "Unknown support channel"),
    ),
    security(("serv8:supplier:vendor:write" = [])))]
pub async fn create_supplier(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<CreateSupplierBody>,
) -> Result<(StatusCode, Json<serde_json::Value>), (StatusCode, String)> {
    let a =
        crate::auth::verify_cert_or_token(&state.workload_registry, &state.shell_config, &headers)
            .await?;
    let env_id = crate::auth::require_request_env(&headers, &a)?;
    crate::policy::require(
        &state.policy,
        &a,
        &headers,
        sentin8::shield::EvalTarget::new("serv8:supplier:vendor:write"),
    )
    .await?;

    if !matches!(req.support_channel.as_str(), "api" | "email" | "portal") {
        return Err((
            StatusCode::BAD_REQUEST,
            "support_channel must be api, email or portal".to_string(),
        ));
    }

    // A credential-shaped value is refused: the contract is a REFERENCE. A
    // caller that pastes a secret here is telling us the integration is wrong,
    // and silently storing it would put a credential in an application table.
    if let Some(cred) = req.credential_ref.as_deref() {
        if cred.len() > 512 || cred.contains("-----BEGIN") || cred.starts_with("sk-") {
            return Err((
                StatusCode::BAD_REQUEST,
                "credential_ref must be a reference into the secret plane, not a credential value"
                    .to_string(),
            ));
        }
    }

        // A transaction is REQUIRED: `set_tenant_context` sets the RLS context with
    // `set_config(..., true)` - transaction-local - so on an autocommit pooled
    // connection the context evaporates before the first statement and every
    // write violates row-level security.
    let mut conn = state.pool.begin().await.map_err(err_db)?;
    store::set_tenant_context(&mut conn, env_id, &a)
        .await
        .map_err(err_db)?;
    let id: Uuid = sqlx::query_scalar(
        r#"INSERT INTO supplier.suppliers (env_id, name, support_channel, support_ref, credential_ref)
           VALUES ($1, $2, $3, $4, $5) RETURNING id"#,
    )
    .bind(env_id)
    .bind(&req.name)
    .bind(&req.support_channel)
    .bind(&req.support_ref)
    .bind(&req.credential_ref)
    .fetch_one(&mut *conn)
    .await
    .map_err(err_db)?;

    conn.commit().await.map_err(err_db)?;
    Ok((StatusCode::CREATED, Json(serde_json::json!({ "id": id }))))
}

/// The body for attaching a contract.
#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateContractBody {
    /// `uc`, `msa` or `sow`.
    pub kind: String,
    /// The document's reference.
    pub reference: String,
    /// The service it underpins.
    pub catalogue_item_id: Uuid,
    /// When it starts, `YYYY-MM-DD`.
    pub effective_from: String,
}

/// Attach a contract to a supplier.
///
/// A retired supplier cannot take a new contract, and a UC names both the
/// supplier and the service it underpins.
#[utoipa::path(post, path = "/v1/suppliers/{id}/contracts", tag = "suppliers",
    request_body = CreateContractBody,
    params(("id" = Uuid, Path, description = "Supplier id")),
    responses(
        (status = 201, description = "Attached"),
        (status = 409, description = "The supplier is not active"),
    ),
    security(("serv8:supplier:contract:write" = [])))]
pub async fn create_contract(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(supplier_id): Path<Uuid>,
    Json(req): Json<CreateContractBody>,
) -> Result<(StatusCode, Json<serde_json::Value>), (StatusCode, String)> {
    let a =
        crate::auth::verify_cert_or_token(&state.workload_registry, &state.shell_config, &headers)
            .await?;
    let env_id = crate::auth::require_request_env(&headers, &a)?;
    crate::policy::require(
        &state.policy,
        &a,
        &headers,
        sentin8::shield::EvalTarget::new("serv8:supplier:contract:write"),
    )
    .await?;

    let start =
        chrono::NaiveDate::parse_from_str(&req.effective_from, "%Y-%m-%d").map_err(|_| {
            (
                StatusCode::BAD_REQUEST,
                "effective_from must be YYYY-MM-DD".to_string(),
            )
        })?;

    let mut tx = state.pool.begin().await.map_err(err_db)?;
    store::set_tenant_context(&mut tx, env_id, &a)
        .await
        .map_err(err_db)?;

    let supplier_state: Option<String> =
        sqlx::query_scalar("SELECT state FROM supplier.suppliers WHERE env_id = $1 AND id = $2")
            .bind(env_id)
            .bind(supplier_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(err_db)?;

    match supplier_state.as_deref() {
        Some("active") => {}
        Some(other) => {
            return Err((
                StatusCode::CONFLICT,
                format!("a {other} supplier cannot take a new contract"),
            ))
        }
        None => return Err((StatusCode::NOT_FOUND, "no such supplier".to_string())),
    }

    let id: Uuid = sqlx::query_scalar(
        r#"INSERT INTO supplier.supplier_contracts
             (env_id, supplier_id, kind, reference, catalogue_item_id, effective_from)
           VALUES ($1, $2, $3, $4, $5, $6) RETURNING id"#,
    )
    .bind(env_id)
    .bind(supplier_id)
    .bind(&req.kind)
    .bind(&req.reference)
    .bind(req.catalogue_item_id)
    .bind(start)
    .fetch_one(&mut *tx)
    .await
    .map_err(err_db)?;

    let payload = serde_json::json!({
        "supplier_id": supplier_id,
        "contract_id": id,
        "catalogue_item_id": req.catalogue_item_id,
    });
    sentin8::bus::outbox::insert_outbox_row(
        &mut *tx,
        env_id,
        "serv8-supplier",
        events::CONTRACT_CHANGED,
        &payload,
    )
    .await
    .map_err(err_db)?;
    tx.commit().await.map_err(err_db)?;

    Ok((StatusCode::CREATED, Json(serde_json::json!({ "id": id }))))
}

/// List vendor tickets.
#[utoipa::path(get, path = "/v1/vendor-tickets", tag = "vendor",
    responses((status = 200, description = "Vendor tickets")),
    security(("serv8:supplier:vendor_ticket:read" = [])))]
pub async fn list_vendor_tickets(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<serde_json::Value>>, (StatusCode, String)> {
    let a =
        crate::auth::verify_cert_or_token(&state.workload_registry, &state.shell_config, &headers)
            .await?;
    let env_id = crate::auth::require_request_env(&headers, &a)?;
    crate::policy::require(
        &state.policy,
        &a,
        &headers,
        sentin8::shield::EvalTarget::new("serv8:supplier:vendor_ticket:read"),
    )
    .await?;

        // A transaction is REQUIRED: `set_tenant_context` sets the RLS context with
    // `set_config(..., true)` - transaction-local - so on an autocommit pooled
    // connection the context evaporates before the first statement and every
    // write violates row-level security.
    let mut conn = state.pool.begin().await.map_err(err_db)?;
    store::set_tenant_context(&mut conn, env_id, &a)
        .await
        .map_err(err_db)?;
    let rows = sqlx::query_as::<
        _,
        (
            Uuid,
            Uuid,
            Uuid,
            Option<String>,
            String,
            String,
            Option<String>,
        ),
    >(
        r#"SELECT id, supplier_id, incident_id, external_ref, state, subject, failure_detail
           FROM supplier.vendor_tickets WHERE env_id = $1 ORDER BY created_at DESC"#,
    )
    .bind(env_id)
    .fetch_all(&mut *conn)
    .await
    .map_err(err_db)?;

    conn.commit().await.map_err(err_db)?;
    Ok(Json(
        rows.into_iter()
            .map(
                |(id, supplier_id, incident_id, external_ref, vstate, subject, failure)| {
                    serde_json::json!({
                        "id": id, "supplier_id": supplier_id, "incident_id": incident_id,
                        "external_ref": external_ref, "state": vstate,
                        "subject": subject, "failure_detail": failure,
                    })
                },
            )
            .collect(),
    ))
}

/// The body for opening a vendor ticket.
#[derive(Debug, Deserialize, ToSchema)]
pub struct VendorTicketBody {
    /// The supplier.
    pub supplier_id: Uuid,
    /// The internal incident it tracks.
    pub incident_id: Uuid,
    /// A summary.
    pub subject: String,
}

/// Open a vendor ticket for an incident.
///
/// One ticket per supplier and incident: a duplicate attempt updates rather than
/// opening a second one, so the internal incident always has one vendor
/// counterpart.
#[utoipa::path(post, path = "/v1/vendor-tickets", tag = "vendor",
    request_body = VendorTicketBody,
    responses(
        (status = 201, description = "Opened"),
        (status = 200, description = "Already tracked"),
    ),
    security(("serv8:supplier:vendor_ticket:write" = [])))]
pub async fn open_vendor_ticket(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<VendorTicketBody>,
) -> Result<(StatusCode, Json<serde_json::Value>), (StatusCode, String)> {
    let a =
        crate::auth::verify_cert_or_token(&state.workload_registry, &state.shell_config, &headers)
            .await?;
    let env_id = crate::auth::require_request_env(&headers, &a)?;
    crate::policy::require(
        &state.policy,
        &a,
        &headers,
        sentin8::shield::EvalTarget::new("serv8:supplier:vendor_ticket:write"),
    )
    .await?;

    let mut tx = state.pool.begin().await.map_err(err_db)?;
    store::set_tenant_context(&mut tx, env_id, &a)
        .await
        .map_err(err_db)?;

    let existing: Option<(Uuid, String)> = sqlx::query_as(
        "SELECT id, state FROM supplier.vendor_tickets WHERE env_id = $1 AND supplier_id = $2 AND incident_id = $3",
    )
    .bind(env_id)
    .bind(req.supplier_id)
    .bind(req.incident_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(err_db)?;

    if let Some((id, vstate)) = existing {
        if !crate::domain::should_open_vendor_ticket(Some(&vstate)) {
            return Ok((
                StatusCode::OK,
                Json(serde_json::json!({ "id": id, "state": vstate, "created": false })),
            ));
        }
    }

    let id: Uuid = sqlx::query_scalar(
        r#"INSERT INTO supplier.vendor_tickets
             (env_id, supplier_id, incident_id, state, subject)
           VALUES ($1, $2, $3, 'opened', $4)
           ON CONFLICT (env_id, supplier_id, incident_id) DO UPDATE
             SET state = 'opened', subject = EXCLUDED.subject, updated_at = now()
           RETURNING id"#,
    )
    .bind(env_id)
    .bind(req.supplier_id)
    .bind(req.incident_id)
    .bind(&req.subject)
    .fetch_one(&mut *tx)
    .await
    .map_err(err_db)?;

    let payload = serde_json::json!({
        "vendor_ticket_id": id,
        "supplier_id": req.supplier_id,
        "incident_id": req.incident_id,
    });
    sentin8::bus::outbox::insert_outbox_row(
        &mut *tx,
        env_id,
        "serv8-supplier",
        events::VENDOR_TICKET_OPENED,
        &payload,
    )
    .await
    .map_err(err_db)?;
    tx.commit().await.map_err(err_db)?;

    Ok((
        StatusCode::CREATED,
        Json(serde_json::json!({ "id": id, "created": true })),
    ))
}

/// The body for setting a communication preference.
#[derive(Debug, Deserialize, ToSchema)]
pub struct PreferenceBody {
    /// The channel.
    pub channel: String,
    /// Whether they opted in.
    pub opted_in: bool,
    /// Why we may contact them on this channel.
    pub lawful_basis: String,
}

/// Set a customer's communication preference.
///
/// The lawful basis is mandatory: a preference without one is refused, and
/// marketing consent is never inferred from a support interaction.
#[utoipa::path(put, path = "/v1/customers/{id}/preferences", tag = "customers",
    request_body = PreferenceBody,
    params(("id" = Uuid, Path, description = "Customer id")),
    responses(
        (status = 204, description = "Recorded"),
        (status = 422, description = "No lawful basis"),
    ),
    security(("serv8:supplier:customer:write" = [])))]
pub async fn put_preference(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(customer_id): Path<Uuid>,
    Json(req): Json<PreferenceBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let a =
        crate::auth::verify_cert_or_token(&state.workload_registry, &state.shell_config, &headers)
            .await?;
    let env_id = crate::auth::require_request_env(&headers, &a)?;
    crate::policy::require(
        &state.policy,
        &a,
        &headers,
        sentin8::shield::EvalTarget::new("serv8:supplier:customer:write"),
    )
    .await?;

    if !crate::domain::preference_is_lawful(&req.lawful_basis) {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            "a communication preference requires a lawful basis".to_string(),
        ));
    }

        // A transaction is REQUIRED: `set_tenant_context` sets the RLS context with
    // `set_config(..., true)` - transaction-local - so on an autocommit pooled
    // connection the context evaporates before the first statement and every
    // write violates row-level security.
    let mut conn = state.pool.begin().await.map_err(err_db)?;
    store::set_tenant_context(&mut conn, env_id, &a)
        .await
        .map_err(err_db)?;
    sqlx::query(
        r#"INSERT INTO supplier.communication_preferences
             (env_id, customer_id, channel, opted_in, lawful_basis)
           VALUES ($1, $2, $3, $4, $5)
           ON CONFLICT (customer_id, channel) DO UPDATE
             SET opted_in = EXCLUDED.opted_in, lawful_basis = EXCLUDED.lawful_basis"#,
    )
    .bind(env_id)
    .bind(customer_id)
    .bind(&req.channel)
    .bind(req.opted_in)
    .bind(&req.lawful_basis)
    .execute(&mut *conn)
    .await
    .map_err(err_db)?;

    conn.commit().await.map_err(err_db)?;
    Ok(StatusCode::NO_CONTENT)
}

/// The body for recording feedback.
#[derive(Debug, Deserialize, ToSchema)]
pub struct FeedbackBody {
    /// The ticket it concerns.
    pub ticket_id: Uuid,
    /// The customer, when known.
    pub customer_id: Option<Uuid>,
    /// A sentiment score from -1 to 1.
    pub sentiment: f64,
}

/// Record post-ticket feedback.
///
/// One per ticket, so a re-analysis updates rather than duplicating. A negative
/// reading is flagged to the responsible manager through the event, never
/// silently closed.
#[utoipa::path(post, path = "/v1/feedback", tag = "feedback",
    request_body = FeedbackBody,
    responses((status = 201, description = "Recorded")),
    security(("serv8:supplier:feedback:write" = [])))]
pub async fn record_feedback(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<FeedbackBody>,
) -> Result<(StatusCode, Json<serde_json::Value>), (StatusCode, String)> {
    let a =
        crate::auth::verify_cert_or_token(&state.workload_registry, &state.shell_config, &headers)
            .await?;
    let env_id = crate::auth::require_request_env(&headers, &a)?;
    crate::policy::require(
        &state.policy,
        &a,
        &headers,
        sentin8::shield::EvalTarget::new("serv8:supplier:feedback:write"),
    )
    .await?;

    let reading = crate::domain::classify_sentiment(req.sentiment);
    let reading_code = match reading {
        Sentiment::Positive => "positive",
        Sentiment::Neutral => "neutral",
        Sentiment::Negative => "negative",
    };
    let escalated = crate::domain::requires_escalation(reading);

    let mut tx = state.pool.begin().await.map_err(err_db)?;
    store::set_tenant_context(&mut tx, env_id, &a)
        .await
        .map_err(err_db)?;

    sqlx::query(
        r#"INSERT INTO supplier.feedback
             (env_id, ticket_id, customer_id, sentiment, state, escalated)
           VALUES ($1, $2, $3, $4, $5, $6)
           ON CONFLICT (env_id, ticket_id) DO UPDATE
             SET sentiment = EXCLUDED.sentiment,
                 state = EXCLUDED.state,
                 escalated = EXCLUDED.escalated"#,
    )
    .bind(env_id)
    .bind(req.ticket_id)
    .bind(req.customer_id)
    .bind(req.sentiment)
    .bind(reading_code)
    .bind(escalated)
    .execute(&mut *tx)
    .await
    .map_err(err_db)?;

    let payload = serde_json::json!({
        "ticket_id": req.ticket_id,
        "sentiment": reading_code,
        "escalated": escalated,
    });
    sentin8::bus::outbox::insert_outbox_row(
        &mut *tx,
        env_id,
        "serv8-supplier",
        events::FEEDBACK_RECEIVED,
        &payload,
    )
    .await
    .map_err(err_db)?;
    tx.commit().await.map_err(err_db)?;

    Ok((
        StatusCode::CREATED,
        Json(serde_json::json!({ "state": reading_code, "escalated": escalated })),
    ))
}

/// List feedback, most recent first.
#[utoipa::path(get, path = "/v1/feedback", tag = "feedback",
    responses((status = 200, description = "Feedback")),
    security(("serv8:supplier:feedback:read" = [])))]
pub async fn list_feedback(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<serde_json::Value>>, (StatusCode, String)> {
    let a =
        crate::auth::verify_cert_or_token(&state.workload_registry, &state.shell_config, &headers)
            .await?;
    let env_id = crate::auth::require_request_env(&headers, &a)?;
    crate::policy::require(
        &state.policy,
        &a,
        &headers,
        sentin8::shield::EvalTarget::new("serv8:supplier:feedback:read"),
    )
    .await?;

        // A transaction is REQUIRED: `set_tenant_context` sets the RLS context with
    // `set_config(..., true)` - transaction-local - so on an autocommit pooled
    // connection the context evaporates before the first statement and every
    // write violates row-level security.
    let mut conn = state.pool.begin().await.map_err(err_db)?;
    store::set_tenant_context(&mut conn, env_id, &a)
        .await
        .map_err(err_db)?;
    let rows = sqlx::query_as::<_, (Uuid, f64, String, bool, chrono::DateTime<chrono::Utc>)>(
        "SELECT ticket_id, sentiment, state, escalated, created_at FROM supplier.feedback WHERE env_id = $1 ORDER BY created_at DESC",
    )
    .bind(env_id)
    .fetch_all(&mut *conn)
    .await
    .map_err(err_db)?;

    conn.commit().await.map_err(err_db)?;
    Ok(Json(
        rows.into_iter()
            .map(|(ticket_id, sentiment, state, escalated, created_at)| {
                serde_json::json!({
                    "ticket_id": ticket_id, "sentiment": sentiment,
                    "state": state, "escalated": escalated, "created_at": created_at,
                })
            })
            .collect(),
    ))
}
