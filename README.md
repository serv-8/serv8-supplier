# Serv8:Supplier - Supplier & Customer Relationship Service

**Website: [serv.sentin8.dev](https://serv.sentin8.dev/)** - the product pages, the design of record per service, and the security model.

## Summary

Serv8:Supplier implements SUPP and CRM. It holds the supplier register with
underpinning contracts and support channels, bridges incidents to vendor tickets,
and holds the customer register with communication preferences and post-ticket
feedback.

## Motivation

Third-party dependencies are where incident resolution stalls: the internal team
cannot fix a supplier's outage, and nobody owns opening the vendor ticket. At the
same time, customer relationship data is usually kept in a separate system that
the service desk cannot see, so a dissatisfied customer is discovered later rather
than at the moment of the interaction. Both belong beside the service and incident
data they describe.

## Architecture & High-Level Design

```mermaid
graph TD
    CI["Serv8:CMDB (affected CI)"] --> DEP["supplier dependency resolution"]
    DEP --> SUP["supplier + UC"]
    SUP -->|"support channel"| VEN["vendor API / email"]
    VEN --> VT["vendor ticket"]
    TKT["Serv8:Ticket (incident)"] --> VT
    TKT -->|"close event"| FB["feedback analysis"]
    FB --> CUST["customer + preferences"]
    FB -->|"negative sentiment"| MGR["responsible manager"]
```

## Key Traits and Data Structures

- `Supplier`: state, support channel, support reference, credential reference.
- `SupplierContract`: kind (UC, MSA, SOW), reference, validity dates, linked
  catalogue item.
- `VendorTicket`: internal incident correlation, external reference, state.
- `CustomerGroup` + `Customer` + `CommunicationPreference`: the CRM register with
  a mandatory lawful basis per preference.
- `Feedback`: sentiment per ticket, with an escalation flag.

## Rationale, Trade-offs, and Alternatives

**Why the vendor bridge is event-driven.** The supplier correlation is derived from
the affected CI, and the affected CI is only known once the incident exists. An
event consumer keeps the ticket service ignorant of supplier topology instead of
adding a synchronous supplier lookup to the intake path.

**Why preferences require a lawful basis.** A support interaction is not marketing
consent. Requiring the basis at write means the CRM register cannot be used for a
purpose nobody recorded.

**Why vendor credentials are references.** A supplier API credential in a table is
a supply-chain compromise waiting to happen. The bridge resolves the reference at
call time.

## Internal Implementation & Invariants

- Supplier credentials are references only.
- A preference cannot exist without a lawful basis.
- One feedback row per ticket.
- One vendor ticket per supplier and incident.
- A UC references both a supplier and a catalogue item.
- A retired supplier cannot be attached to a new contract.

## Development

```bash
make build
make enroll
```

## Unresolved Questions / Future Designs

- Ingesting vendor replies back onto the vendor ticket.
- Cross-channel customer identity resolution.
- Supplier scorecards and contractual credit.
