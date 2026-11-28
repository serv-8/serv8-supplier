// SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
// SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
// SPDX-FileCopyrightText: Copyright Contributors to the Serv8:Supplier
// SPDX-License-Identifier: Apache-2.0

//! Service self-registration data for Serv8:Supplier.
//!
//! Output via `--print-registration`. `sentin8-cli vertical enroll` provisions
//! the platform and vertical rows from it.
//!
//! See `registry.md` and `DESIGN.md` section 4.

use sentin8::registration::{
    AdminScope, M2mGrant, PgRole, PolicySetDecl, Registration, SqlMigration,
};

/// The pages Sentin8:Dash renders for this service.
///
/// Declared rather than discovered: Dash builds its sidebar from this list,
/// so a page that is not here is unreachable no matter what the renderer knows
/// about. The icons are Material Icons code points.
const ADMIN_PAGES: &[sentin8::registration::AdminUiPage] = &[sentin8::registration::AdminUiPage {
    route: "suppliers",
    label: "Suppliers",
    ui_endpoint: "/v1/admin/ui/suppliers",
    data_endpoint: "/v1/health",
    icon: "0xe7f0",
}];

const SQL_1_INIT: &str = include_str!("../sql/init.sql");

const PG_ROLES: &[PgRole] = &[PgRole {
    scope: "serv8:supplier:read,serv8:supplier:write",
    role: "serv8_supplier_service",
    bypass_rls: false,
    database: "serv8",
    cross_schema_grants: &[],
}];

const ADMIN_SCOPES: &[AdminScope] = &[
    AdminScope::Tuple("serv8:supplier:admin", "serv8:supplier:vendor:read"),
    AdminScope::Tuple("serv8:supplier:admin", "serv8:supplier:vendor:write"),
    AdminScope::Tuple("serv8:supplier:admin", "serv8:supplier:contract:write"),
    AdminScope::Tuple("serv8:supplier:admin", "serv8:supplier:vendor_ticket:read"),
    AdminScope::Tuple("serv8:supplier:admin", "serv8:supplier:vendor_ticket:write"),
    AdminScope::Tuple("serv8:supplier:admin", "serv8:supplier:customer:read"),
    AdminScope::Tuple("serv8:supplier:admin", "serv8:supplier:customer:write"),
    AdminScope::Tuple("serv8:supplier:admin", "serv8:supplier:feedback:read"),
    AdminScope::Tuple("serv8:supplier:admin", "serv8:supplier:feedback:write"),
];

const M2M_GRANTS: &[M2mGrant] = &[
    M2mGrant {
        workload: "serv8:supplier",
        scopes: &["sentin8:bus:produce", "sentin8:bus:consume"],
    },
    M2mGrant {
        workload: "supplier",
        scopes: &["sentin8:bus:produce", "sentin8:bus:consume"],
    },
    M2mGrant {
        workload: "serv8:supplier-policy",
        scopes: &["sentin8:bus:consume", "sentin8:stat:measure"],
    },
    M2mGrant {
        workload: "supplier-policy",
        scopes: &["sentin8:bus:consume", "sentin8:stat:measure"],
    },
    M2mGrant {
        workload: "supplier-audit",
        scopes: &["sentin8:sys:audit:write"],
    },
];

const POLICIES: &[PolicySetDecl] = &[PolicySetDecl {
    policy_set_name: "serv8-supplier-authorization",
    description: "Read in the environment; write behind the administrative scope.",
    policies: r#"
permit(
    principal,
    action,
    resource
) when {
    principal.env_id == resource.env_id
    && principal.has_scope("serv8:supplier:admin")
};
"#,
    schema: None,
    mode: "enforced",
    default_enabled: true,
}];

use sentin8::registration::EventTriggerDecl;

/// The events this service consumes.
///
/// A reaction this service owns is a direct consumer of the stream, not a
/// function: the vertical routes work to the service that owns it.
fn event_triggers() -> &'static [EventTriggerDecl] {
    use std::sync::OnceLock;
    static TRIGGERS: OnceLock<&'static [EventTriggerDecl]> = OnceLock::new();
    TRIGGERS.get_or_init(|| {
        let decls = vec![
            EventTriggerDecl {
                event_type: "serv8:ticket:incident:created",
                target: serde_json::json!({ "kind": "direct" }),
                consumer_group: "serv8-supplier-vendor",
                retry: serde_json::json!({ "max_retries": 5, "backoff": "exponential" }),
            },
            EventTriggerDecl {
                event_type: "serv8:ticket:incident:closed",
                target: serde_json::json!({ "kind": "direct" }),
                consumer_group: "serv8-supplier-feedback",
                retry: serde_json::json!({ "max_retries": 5, "backoff": "exponential" }),
            },
        ];
        Box::leak(decls.into_boxed_slice())
    })
}

/// Print the registration JSON for the CLI.
///
/// # Errors
///
/// Propagates a serialization failure rather than emitting a partial document.
pub fn print(section: Option<String>) -> anyhow::Result<()> {
    let reg = Registration {
        service_type: "serv8:supplier",
        subdomain: "supplier",
        health_path: "/v1/health",
        admin_scopes: ADMIN_SCOPES,
        error_codes: &[],
        consent_providers: &[],
        consent_flows: &[],
        admin_ui: Some(sentin8::registration::AdminUi {
            label: "Serv8 Supplier",
            icon: "0xe7f0",
            service_flag: "serv8_supplier",
            pages: ADMIN_PAGES,
        }),
        sql_migrations: vec![SqlMigration {
            version: 1,
            name: "init",
            sql: SQL_1_INIT,
        }],
        pg_roles: PG_ROLES,
        policies: POLICIES,
        relations: &[],
        event_triggers: event_triggers(),
        schedules: &[],
        audit_findings: None,
        service_actions: None,
        m2m_grants: Some(M2M_GRANTS),
        openapi_url: "/openapi.json",
        openapi: crate::openapi::dump,
    };
    sentin8::registration::print_registration(section, &reg, crate::openapi::dump)
}
