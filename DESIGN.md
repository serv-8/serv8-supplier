# Serv8:Supplier - Detailed Design Document

> Audience: maintainers and reviewers modifying Supplier Management and Customer
> Relationship Management. For the vertical context read `../DESIGN.md`; for
> business functionality read `BUSINESS.md`.

## 1. Scope & Context

Serv8:Supplier owns SUPP and CRM: the supplier register with its underpinning
contracts and support channels, the vendor ticket bridge, the customer register
with communication preferences, and post-ticket feedback.

**Owns:** `supplier` schema - `suppliers`, `supplier_contracts`, `vendor_tickets`,
`customer_groups`, `customers`, `communication_preferences`, `feedback`,
`outbox`, `audit_journal`.

**Does not own:** the SLA definition (`serv8-catalog`), the incident that triggers
a vendor ticket (`serv8:ticket`), the ticket sentiment model (`sentin8-ai`),
the external vendor's own system.

### System context

```mermaid
graph TD
    subgraph s8["serv8"]
        SUP["Serv8:Supplier"]
        CAT["Serv8:Catalog"]
        TKT["Serv8:Ticket"]
        OPS["Serv8:Ops"]
        AGT["Serv8:Agent"]
    end
    subgraph plat["platform"]
        AI["Sentin8:AI"]
        BUS["Sentin8:Bus"]
        BFF["Sentin8:BFF"]
        SYS["Sentin8:Sys"]
        STOR["Sentin8:Storage"]
    end
    VENDOR["Vendor support API / email"]
    SM["Supplier manager ·<br/>account manager"]

    SM -->|"user token via BFF"| BFF
    BFF --> SUP
    AI -->|"M2M: sentiment, vendor bridge"| SUP
    SUP -->|"M2M: vendor API / SMTP"| VENDOR
    SUP -->|"public API: UC attachment"| CAT
    BUS -->|"incident created (correlation)"| SUP
    SUP -->|"outbox -> produce"| BUS
    SUP -->|"attachments by reference"| STOR
    SUP -->|"POST /v1/audit"| SYS
```

### Container view

```mermaid
graph TD
    subgraph api["API layer"]
        A1["/v1/suppliers"]
        A2["/v1/suppliers/{id}/contracts"]
        A3["/v1/vendor-tickets"]
        A4["/v1/customer-groups"]
        A5["/v1/customers"]
        A6["/v1/feedback"]
        A7["/v1/admin/*"]
    end
    subgraph dom["Domain layer"]
        D1["supplier lifecycle"]
        D2["vendor ticket bridge"]
        D3["customer identity + preferences"]
        D4["feedback ingestion"]
    end
    subgraph store["Storage"]
        DB[("supplier schema")]
        OB["supplier.outbox"]
        AJ["supplier.audit_journal"]
    end
    subgraph workers["Workers"]
        INC["incident-created consumer<br/>(vendor correlation)"]
        REL["outbox relay"]
        AU["audit pusher"]
    end
    A1 & A2 & A3 & A4 & A5 & A6 & A7 --> D1 & D2 & D3 & D4
    D1 & D2 & D3 & D4 --> DB
    D2 --> OB
    D4 --> OB
    INC --> DB
    REL --> OB
    AU --> AJ
```

## 2. Runtime Architecture

### Vendor ticket bridge

```mermaid
sequenceDiagram
    autonumber
    participant TKT as Serv8:Ticket
    participant BUS as Sentin8:Bus
    participant SUP as Serv8:Supplier
    participant AI as Sentin8:AI
    participant AGT as Serv8:Agent
    participant V as Vendor support
    participant SYS as Sentin8:Sys

    TKT->>BUS: serv8:ticket:incident:created (with affected CI and item)
    BUS-->>SUP: consume (group serv8:supplier:vendor)
    SUP->>SUP: resolve CI -> supplier via supplier_contracts
    alt no supplier dependency
        SUP->>SUP: no action
    else supplier dependency and supplier has support API
        SUP->>AI: trigger supplier agent (draft vendor ticket)
        AI->>AGT: gate evaluate {risk_class: external_communication}
        AGT-->>AI: allow (draft only, no external write yet)
        AI->>SUP: M2M POST /v1/vendor-tickets (proposed)
        SUP->>V: open ticket (M2M or email, scoped credential)
        V-->>SUP: vendor reference
        SUP->>SUP: record vendor_tickets + link internal incident
        SUP->>BUS: outbox serv8:supplier:vendor_ticket:opened
        SUP->>SYS: POST /v1/audit
    end
```

### Feedback ingestion

```mermaid
sequenceDiagram
    autonumber
    participant TKT as Serv8:Ticket
    participant BUS as Sentin8:Bus
    participant AI as Sentin8:AI
    participant SUP as Serv8:Supplier
    participant MGR as Responsible manager

    TKT->>BUS: serv8:ticket:incident:closed
    BUS-->>AI: feedback agent trigger
    AI->>SUP: M2M GET /v1/feedback/survey?ticket_id= (optional survey state)
    Note over AI: collects survey response or infers<br/>sentiment from the closed conversation
    AI->>SUP: M2M POST /v1/feedback {sentiment, signals}
    SUP->>SUP: INSERT feedback
    alt sentiment negative above threshold
        SUP->>BUS: outbox serv8:supplier:feedback:received (dissatisfied)
        BUS-->>MGR: notification
    end
```

## 3. Data Model

```mermaid
erDiagram
    SUPPLIERS ||--o{ SUPPLIER_CONTRACTS : "bound by"
    SUPPLIERS ||--o{ VENDOR_TICKETS : "receives"
    CUSTOMER_GROUPS ||--o{ CUSTOMERS : "contains"
    CUSTOMERS ||--o{ COMMUNICATION_PREFERENCES : "declares"
    CUSTOMERS ||--o{ FEEDBACK : "gives"

    SUPPLIERS {
        uuid id PK
        text name
        text state "active|suspended|retired"
        text support_channel "api|email|portal"
        text support_ref
        text credential_ref
        uuid env_id
    }
    SUPPLIER_CONTRACTS {
        uuid id PK
        uuid supplier_id FK
        text kind "uc|msa|sow"
        text reference
        uuid catalogue_item_id
        date effective_from
        date effective_to
        uuid env_id
    }
    VENDOR_TICKETS {
        uuid id PK
        uuid supplier_id FK
        uuid incident_id
        text external_ref
        text state "proposed|opened|updated|closed"
        text subject
        text body_ref
        uuid env_id
    }
    CUSTOMER_GROUPS {
        uuid id PK
        text name
        text kind "internal|external"
        uuid env_id
    }
    CUSTOMERS {
        uuid id PK
        uuid group_id FK
        text display_name
        text contact_sub
        text contact_email_ref
        text state "active|inactive"
        uuid env_id
    }
    COMMUNICATION_PREFERENCES {
        uuid id PK
        uuid customer_id FK
        text channel
        boolean opted_in
        text lawful_basis
        uuid env_id
    }
    FEEDBACK {
        uuid id PK
        uuid ticket_id UK
        uuid customer_id FK
        numeric sentiment
        jsonb signals
        text state "positive|neutral|negative"
        boolean escalated
        uuid env_id
    }
```

| Table | RLS | Notes |
|---|---|---|
| `suppliers` | env-scoped | `credential_ref` is a reference to a secret, never the secret |
| `supplier_contracts` | env-scoped | `catalogue_item_id` links the UC to a service; the catalogue validates it on read |
| `vendor_tickets` | env-scoped | `external_ref` is the vendor's identifier; the internal incident is the correlation |
| `customer_groups` | env-scoped | `internal` groups are teams; `external` groups are customers |
| `customers` | env-scoped | Contact email held by reference or as an address, never a credential |
| `communication_preferences` | env-scoped | `lawful_basis` is mandatory; a preference without a basis is refused |
| `feedback` | env-scoped, holder-scoped | One per ticket; a customer sees only their own |

## 4. API Surface

| Method | Path | Audience | Authorization | Emits |
|---|---|---|---|---|
| GET/POST | `/v1/suppliers` | supplier manager | `serv8:supplier:vendor:read` / `:write` | - |
| GET/POST | `/v1/suppliers/{id}/contracts` | supplier manager | `serv8:supplier:contract:write` | `contract:changed` |
| GET | `/v1/vendor-tickets` | supplier manager, agent | `serv8:supplier:vendor_ticket:read` | - |
| POST | `/v1/vendor-tickets` | agent (M2M) | `serv8:supplier:vendor_ticket:write` | `vendor_ticket:opened` |
| GET/POST | `/v1/customer-groups` | account manager | `serv8:supplier:customer:read` / `:write` | - |
| GET/POST | `/v1/customers` | account manager | `serv8:supplier:customer:write` | - |
| PUT | `/v1/customers/{id}/preferences` | account manager | `serv8:supplier:customer:write` | - |
| POST | `/v1/feedback` | agent (M2M), customer | `serv8:supplier:feedback:write` | `feedback:received` |
| GET | `/v1/feedback` | manager | `serv8:supplier:feedback:read` | - |
| GET | `/v1/admin/ui/{page}` | Dash | `serv8:supplier:admin:ui:read` | - |

## 5. Cross-Cutting Concerns

- **Credential handling.** Every supplier credential is a reference. The vendor
  bridge resolves it at call time from the secret plane; it never enters a table
  or a log line.
- **External communication gating.** Opening a vendor ticket sends information
  outside the organisation. It is classified `external_communication` and is
  gated; only the vendor API path with a pre-agreed contract may proceed without
  a per-message approval.
- **Communication lawfulness.** A customer preference without a `lawful_basis` is
  refused at write. Marketing consent is never inferred from a support
  interaction.
- **Feedback attribution.** `feedback.ticket_id` is unique, so a re-run of the
  feedback agent updates the existing record rather than duplicating it.
- **Audit.** Contract changes, vendor ticket openings, and dissatisfaction
  escalations are audited.

## 6. Failure Modes & Recovery

```mermaid
flowchart TD
    A["vendor ticket proposed"] --> B{"supplier channel"}
    B -->|api| C{"credential resolves?"}
    C -->|no| D["state=proposed, alert supplier manager<br/>no silent drop"]
    C -->|yes| E["call vendor API"]
    E -->|5xx| F["retry with backoff; retain proposed"]
    E -->|ok| G["state=opened + external_ref"]
    B -->|email| H["draft queued for human send<br/>(or SMTP with recorded message id)"]
    I["feedback agent"] --> J{"model available?"}
    J -->|no| K["no feedback row; retried on next close event cycle"]
```

- **Vendor API failure.** The vendor ticket stays `proposed` with the failure
  recorded and the supplier manager alerted; the internal incident continues
  without a vendor reference.
- **Vendor credential expired.** The bridge fails loudly with the supplier and
  contract named; the incident is not blocked.
- **Feedback model unavailable.** No sentiment is invented; the record is created
  on the retry.

## 7. Concurrency & Performance Model

- Capped pool of 3.
- `feedback.ticket_id` unique; upsert semantics on re-analysis.
- Vendor ticket opening is idempotent on `(supplier_id, incident_id)`.
- External calls happen after the local row is committed (record-then-call), with
  a reconcile step that repairs a crash between.

## 8. Invariants, Insecure-Defaults Rejected, Unsafe Rationale

1. A supplier credential is stored by reference only.
2. A customer preference cannot exist without a `lawful_basis`.
3. At most one feedback row per ticket.
4. One vendor ticket per `(supplier, incident)`.
5. A UC references both a supplier and a catalogue item.
6. An external communication is gated unless it follows a pre-agreed contract
   channel.
7. A retired supplier cannot be attached to a new contract.

No `unsafe`.

## 9. Testing Strategy

| Layer | Covers |
|---|---|
| Unit | Supplier lifecycle, contract validation, preference lawfulness check, sentiment classification mapping |
| Integration | Vendor bridge idempotency and failure retention, feedback upsert, RLS holder scoping |
| Drift | Table parity; channel kinds match the design; credential columns are references |
| E2E | Register a supplier with a UC, raise an incident on a dependent CI, observe a vendor ticket; submit feedback and see the escalation |

## 10. Open Questions

- Whether vendor responses (email replies) should be ingested back into the
  vendor ticket automatically or remain manual.
- Customer identity resolution across channels (an email sender and a portal user
  as the same customer) is a directory concern not modelled here.
- Supplier scorecards and contractual credit application are out of scope.
