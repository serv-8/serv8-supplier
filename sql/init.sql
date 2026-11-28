-- SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
-- SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
-- SPDX-FileCopyrightText: Copyright Contributors to the Serv8:Supplier
-- SPDX-License-Identifier: Apache-2.0

-- Serv8:Supplier - suppliers, contracts, the vendor ticket bridge, customers and
-- feedback. Seven domain tables, all env-scoped and FORCE-RLS (design
-- `serv8-supplier/DESIGN.md` section 3).

CREATE SCHEMA IF NOT EXISTS supplier;

CREATE TABLE IF NOT EXISTS supplier.suppliers (
    id              UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    env_id          UUID NOT NULL,
    name            TEXT NOT NULL,
    state           TEXT NOT NULL DEFAULT 'active'
        CHECK (state IN ('active', 'suspended', 'retired')),
    support_channel TEXT NOT NULL DEFAULT 'email'
        CHECK (support_channel IN ('api', 'email', 'portal')),
    support_ref     TEXT,
    -- A reference into the secret plane. Never the credential itself.
    credential_ref  TEXT,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS supplier.supplier_contracts (
    id              UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    env_id          UUID NOT NULL,
    supplier_id     UUID NOT NULL REFERENCES supplier.suppliers (id) ON DELETE RESTRICT,
    kind            TEXT NOT NULL CHECK (kind IN ('uc', 'msa', 'sow')),
    reference       TEXT NOT NULL,
    -- A UC names both a supplier and the service it underpins.
    catalogue_item_id UUID NOT NULL,
    effective_from  DATE NOT NULL,
    effective_to    DATE,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_supplier_contracts_item
    ON supplier.supplier_contracts (env_id, catalogue_item_id);

CREATE TABLE IF NOT EXISTS supplier.vendor_tickets (
    id              UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    env_id          UUID NOT NULL,
    supplier_id     UUID NOT NULL REFERENCES supplier.suppliers (id) ON DELETE RESTRICT,
    incident_id     UUID NOT NULL,
    external_ref    TEXT,
    state           TEXT NOT NULL DEFAULT 'proposed'
        CHECK (state IN ('proposed', 'opened', 'updated', 'closed')),
    subject         TEXT NOT NULL,
    body_ref        TEXT,
    failure_detail  TEXT,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- One vendor ticket per supplier and incident.
    CONSTRAINT vendor_tickets_pair_key UNIQUE (env_id, supplier_id, incident_id)
);

CREATE TABLE IF NOT EXISTS supplier.customer_groups (
    id              UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    env_id          UUID NOT NULL,
    name            TEXT NOT NULL,
    kind            TEXT NOT NULL DEFAULT 'external' CHECK (kind IN ('internal', 'external')),
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS supplier.customers (
    id              UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    env_id          UUID NOT NULL,
    group_id        UUID REFERENCES supplier.customer_groups (id) ON DELETE SET NULL,
    display_name    TEXT NOT NULL,
    contact_sub     TEXT,
    contact_email_ref TEXT,
    state           TEXT NOT NULL DEFAULT 'active' CHECK (state IN ('active', 'inactive')),
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS supplier.communication_preferences (
    id              UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    env_id          UUID NOT NULL,
    customer_id     UUID NOT NULL REFERENCES supplier.customers (id) ON DELETE CASCADE,
    channel         TEXT NOT NULL,
    opted_in        BOOLEAN NOT NULL DEFAULT false,
    -- Mandatory: marketing consent is never inferred from a support interaction.
    lawful_basis    TEXT NOT NULL,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT communication_preferences_key UNIQUE (customer_id, channel),
    CONSTRAINT communication_preferences_basis CHECK (lawful_basis <> '')
);

CREATE TABLE IF NOT EXISTS supplier.feedback (
    id              UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    env_id          UUID NOT NULL,
    ticket_id       UUID NOT NULL,
    customer_id     UUID REFERENCES supplier.customers (id) ON DELETE SET NULL,
    sentiment       DOUBLE PRECISION NOT NULL DEFAULT 0,
    signals         JSONB NOT NULL DEFAULT '{}',
    state           TEXT NOT NULL DEFAULT 'neutral'
        CHECK (state IN ('positive', 'neutral', 'negative')),
    escalated       BOOLEAN NOT NULL DEFAULT false,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- One piece of feedback per ticket: a re-analysis updates rather than
    -- duplicating.
    CONSTRAINT feedback_ticket_key UNIQUE (env_id, ticket_id)
);

CREATE INDEX IF NOT EXISTS idx_supplier_feedback_negative
    ON supplier.feedback (env_id, created_at DESC) WHERE state = 'negative';

DO $$
DECLARE t TEXT;
BEGIN
    FOR t IN
        SELECT c.relname FROM pg_class c
        JOIN pg_namespace n ON n.oid = c.relnamespace
        WHERE n.nspname = 'supplier' AND c.relkind = 'r'
          AND c.relname NOT IN ('outbox', 'audit_journal')
    LOOP
        EXECUTE format('ALTER TABLE supplier.%I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE supplier.%I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format('DROP POLICY IF EXISTS %I_dml ON supplier.%I', t, t);
        EXECUTE format(
            'CREATE POLICY %I_dml ON supplier.%I '
            'USING (sentin8_context_initialized() AND env_id = sentin8_current_env_id()) '
            'WITH CHECK (sentin8_context_initialized() AND env_id = sentin8_current_env_id())',
            t, t);
    END LOOP;
END $$;

CREATE TABLE IF NOT EXISTS supplier.outbox (
    id              UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    env_id          UUID NOT NULL,
    event_type      TEXT NOT NULL,
    stream_family   TEXT NOT NULL,
    payload         JSONB NOT NULL,
    publisher_id_token  TEXT,
    publisher_subject   TEXT,
    relayed         BOOLEAN NOT NULL DEFAULT false,
    relayed_at      TIMESTAMPTZ,
    relay_attempts  INT NOT NULL DEFAULT 0,
    next_retry_at   TIMESTAMPTZ,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS idx_supplier_outbox_unrelayed
    ON supplier.outbox (created_at) WHERE relayed = false;
ALTER TABLE supplier.outbox ENABLE ROW LEVEL SECURITY;
ALTER TABLE supplier.outbox FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS outbox_select ON supplier.outbox;
CREATE POLICY outbox_select ON supplier.outbox FOR SELECT
    USING (sentin8_context_initialized() AND env_id = sentin8_current_env_id());
DROP POLICY IF EXISTS outbox_insert ON supplier.outbox;
CREATE POLICY outbox_insert ON supplier.outbox FOR INSERT
    WITH CHECK (sentin8_context_initialized() AND env_id = sentin8_current_env_id());
DROP POLICY IF EXISTS outbox_update ON supplier.outbox;
CREATE POLICY outbox_update ON supplier.outbox FOR UPDATE
    USING (sentin8_context_initialized() AND env_id = sentin8_current_env_id())
    WITH CHECK (sentin8_context_initialized() AND env_id = sentin8_current_env_id());

CREATE OR REPLACE FUNCTION supplier.supplier_notify_outbox() RETURNS TRIGGER
LANGUAGE plpgsql AS $fn$
BEGIN
    PERFORM pg_notify('supplier_outbox_changed', '');
    RETURN NEW;
END;
$fn$;
DROP TRIGGER IF EXISTS outbox_notify_trigger ON supplier.outbox;
CREATE TRIGGER outbox_notify_trigger
    AFTER INSERT ON supplier.outbox
    FOR EACH ROW EXECUTE FUNCTION supplier.supplier_notify_outbox();

CREATE TABLE IF NOT EXISTS supplier.audit_journal (
    id              UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    env_id          UUID NOT NULL,
    action          TEXT NOT NULL,
    target_resource_type TEXT,
    target_resource_id    TEXT,
    actor_user_id   TEXT,
    actor_subject_type TEXT,
    severity        TEXT NOT NULL DEFAULT 'info',
    correlation_id  TEXT,
    before_state    JSONB,
    after_state     JSONB,
    details         JSONB,
    pushed          BOOLEAN NOT NULL DEFAULT false,
    pushed_at       TIMESTAMPTZ,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS idx_supplier_audit_journal_unpushed
    ON supplier.audit_journal (created_at) WHERE pushed = false;
ALTER TABLE supplier.audit_journal ENABLE ROW LEVEL SECURITY;
ALTER TABLE supplier.audit_journal FORCE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS audit_journal_dml ON supplier.audit_journal;
CREATE POLICY audit_journal_dml ON supplier.audit_journal
    USING (sentin8_context_initialized() AND env_id = sentin8_current_env_id())
    WITH CHECK (sentin8_context_initialized() AND env_id = sentin8_current_env_id());

GRANT USAGE ON SCHEMA supplier TO serv8_supplier_service;
GRANT SELECT, INSERT, UPDATE, DELETE ON
    supplier.suppliers, supplier.supplier_contracts, supplier.vendor_tickets,
    supplier.customer_groups, supplier.customers,
    supplier.communication_preferences, supplier.feedback,
    supplier.outbox
    TO serv8_supplier_service;

-- The audit journal is append-only to the service and updatable only for
-- the relay watermark. No DELETE: an audit trail that can be deleted is
-- not an audit trail, and the pusher is what marks a row delivered.
GRANT SELECT, INSERT, UPDATE (pushed, pushed_at) ON supplier.audit_journal
    TO serv8_supplier_service;
