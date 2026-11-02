-- Deploy on an INDEPENDENT PostgreSQL service/cluster. A table
-- stored on the same vulnerable local journal disk is not an external
-- rollback or split-brain authority. Configure role/transport security.
CREATE TABLE IF NOT EXISTS ucell_actor_authority (
    actor_id              bytea NOT NULL CHECK (octet_length(actor_id)=16),
    incarnation           bytea NOT NULL CHECK (octet_length(incarnation)=8),
    owner_epoch           bytea NOT NULL CHECK (octet_length(owner_epoch)=8),
    owner_token           bytea NOT NULL CHECK (octet_length(owner_token)=16),
    lease_until           timestamptz NOT NULL,
    generation            bytea NOT NULL CHECK (octet_length(generation)=8),
    segment_path          text NOT NULL CHECK (length(segment_path)>0 AND length(segment_path)<=4096),
    source_sequence       bytea NOT NULL CHECK (octet_length(source_sequence)=8),
    source_tip            bytea NOT NULL CHECK (octet_length(source_tip)=32),
    checkpoint_tip        bytea NOT NULL CHECK (octet_length(checkpoint_tip)=32),
    min_sequence          bytea NOT NULL CHECK (octet_length(min_sequence)=8),
    exact_sequence        bytea NOT NULL CHECK (octet_length(exact_sequence)=8),
    exact_tip             bytea NOT NULL CHECK (octet_length(exact_tip)=32),
    PRIMARY KEY (actor_id, incarnation)
);
-- IMPORTANT: u64/u128 identifiers and counters are binary, not
-- PostgreSQL signed BIGINT; all increments occur under row locks.
-- Grant SELECT/UPDATE/INSERT ONLY to the dedicated runtime role.
-- Synchronous replication and durable WAL settings are an
-- operational precondition for authority failover; do not disable
-- synchronous_commit for these safety-critical transactions.
