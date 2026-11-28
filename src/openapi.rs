// SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
// SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
// SPDX-FileCopyrightText: Copyright Contributors to the Serv8:Supplier
// SPDX-License-Identifier: Apache-2.0

//! OpenAPI document for Serv8:Supplier.

use utoipa::OpenApi;

/// The assembled OpenAPI document.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "Serv8:Supplier",
        description = "Suppliers and the contracts that bind them to a service, the vendor ticket that tracks a third-party dependency, the customer register, and post-ticket feedback.",
        license(name = "Apache-2.0")
    ),
    paths(
        crate::handlers::health,
        crate::status::operational_status,
        crate::admin::render_page,
        crate::handlers::list_suppliers,
        crate::handlers::create_supplier,
        crate::handlers::create_contract,
        crate::handlers::list_vendor_tickets,
        crate::handlers::open_vendor_ticket,
        crate::handlers::put_preference,
        crate::handlers::record_feedback,
        crate::handlers::list_feedback,
    ),
    components(schemas(
        crate::status::OperationalStatus,
        crate::handlers::SupplierView,
        crate::handlers::CreateSupplierBody,
        crate::handlers::CreateContractBody,
        crate::handlers::VendorTicketBody,
        crate::handlers::PreferenceBody,
        crate::handlers::FeedbackBody,
    )),
    tags(
        (name = "health", description = "Liveness"),
        (name = "status", description = "Operational lags"),
        (name = "suppliers", description = "Suppliers and contracts"),
        (name = "vendor", description = "The vendor ticket bridge"),
        (name = "customers", description = "Customers and preferences"),
        (name = "feedback", description = "Post-ticket feedback"),
    )
)]
pub struct SupplierOpenApi;

/// Serialize the OpenAPI document for the registration dump.
///
/// Returns `Value::Null` rather than panicking: this runs inside the CLI's
/// `--print-registration` path, where a panic would surface as an opaque
/// process crash instead of a diagnosable error.
pub fn dump() -> serde_json::Value {
    use utoipa::OpenApi as _;
    serde_json::to_value(SupplierOpenApi::openapi()).unwrap_or(serde_json::Value::Null)
}
