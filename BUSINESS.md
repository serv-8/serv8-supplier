# Serv8:Supplier - Business Requirements & Functionality

> Audience: product owners and business analysts. For architecture read
> `README.md`; for wire-level detail read `DESIGN.md`.

## 1. Business Purpose

Serv8:Supplier makes third-party dependency visible and customer satisfaction
measurable at the moment it matters.

- A supplier, its underpinning contracts, and its support channel are recorded
  against the services they support.
- When an incident is caused by a supplier, a vendor ticket is opened and tracked
  against the internal incident.
- Customer groups, contacts, and communication preferences are recorded with a
  lawful basis.
- Post-ticket sentiment surfaces dissatisfaction before the customer escalates.

## 2. Business Scope (What the Service Provides)

| Capability | What the business gets |
|---|---|
| Supplier register | Vendors with state, support channel, and credential by reference |
| Contract register | UCs, MSAs, and SOWs with validity and service linkage |
| Vendor ticket bridge | Automatic vendor ticket creation and tracking from an incident |
| Customer register | Groups, contacts, and lifecycle state |
| Communication preferences | Per-channel opt-in with a mandatory lawful basis |
| Feedback | Post-ticket sentiment with escalation of negative outcomes |

### What the service does NOT own (business boundary)

| Concern | Owner |
|---|---|
| The contract as an SLA/OLA/UC record | Serv8:Catalog |
| The incident that triggers a vendor ticket | Serv8:Ticket |
| The sentiment model | Sentin8:AI |
| The vendor's own support system | External |

## 3. Business Capabilities

| Capability | Business rule |
|---|---|
| Register a supplier | Support channel and credential reference are declared, never the credential |
| Attach a contract | A UC references a supplier and a catalogue item; a retired supplier is refused |
| Resolve dependency | Supplier attribution comes from the affected CI, not from the ticket text |
| Open a vendor ticket | Idempotent per supplier and incident; failures stay visible |
| Register a customer | Groups separate internal teams from external customers |
| Record a preference | A preference without a lawful basis is refused |
| Collect feedback | One record per ticket; a negative outcome escalates to a manager |

## 4. Business Events (Outbound)

| Event | Fires when |
|---|---|
| `serv8:supplier:contract:changed` | A supplier contract is created or updated |
| `serv8:supplier:vendor_ticket:opened` | A vendor ticket is opened against an incident |
| `serv8:supplier:feedback:received` | Post-ticket sentiment is recorded |

### Consumed

`serv8:ticket:incident:created`, `serv8:ticket:incident:closed`,
`sentin8:sys:service:updated`.

## 5. Business Rules & Invariants

1. Supplier credentials are stored by reference only.
2. A customer preference requires a lawful basis.
3. One feedback row per ticket.
4. One vendor ticket per supplier and incident.
5. A UC references a supplier and a catalogue item.
6. External communication is gated unless it follows a pre-agreed channel.
7. A retired supplier cannot take a new contract.

## 6. Target-User Roles & Use Cases

| Role | Use case |
|---|---|
| Supplier manager | Maintain the supplier register and contracts; track vendor tickets |
| Account manager | Maintain customer groups, contacts, and preferences |
| Service desk agent | See customer context while handling a ticket |
| Supplier agent | Draft and open vendor tickets from an incident |
| Feedback agent | Analyse sentiment and flag dissatisfaction |

## 7. KPIs / Success Criteria

| KPI | Target |
|---|---|
| Supplier-caused incidents with a vendor ticket | 100 percent |
| Vendor tickets with a recorded external reference | Majority |
| Preferences with a recorded lawful basis | 100 percent |
| Negative feedback escalated to a manager | 100 percent |
| Feedback coverage of closed tickets | Increasing trend |

## 8. Dependencies & Reliance on Other Services

| Dependency | Reliance | Degradation |
|---|---|---|
| Serv8:CMDB | Supplier attribution from the affected CI | Vendor bridge cannot attribute; stays proposed |
| Serv8:Ticket | Incident creation and closure events | Bridge and feedback wait |
| Serv8:Catalog | UC service linkage | UC still recorded; the linkage is validated by the catalogue |
| Vendor support API | Ticket opening | Stays proposed with a failure and an alert to the manager |
| Sentin8:Storage | Evidence attachments | Attachment operations fail; records continue |

## 9. Acceptance Criteria

1. A supplier with a UC can be registered against a service.
2. An incident on a supplier-dependent CI opens a vendor ticket.
3. A duplicate vendor bridge attempt does not open a second ticket.
4. A customer preference without a lawful basis is refused.
5. Closing a ticket with a negative outcome flags the manager.
6. No supplier credential appears in any record.

## 10. Open Business Questions

- Whether vendor replies should update the vendor ticket automatically.
- How to resolve one customer across email and portal identities.
- Whether supplier scorecards belong in this service.
