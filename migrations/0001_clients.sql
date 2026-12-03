-- migrations/0001_clients.sql
-- Copyright 2026 aiqiezi. All rights reserved.
-- Use of this source code is governed by the AGPL-3.0
-- license that can be found in the LICENSE file.

create table clients (
    endpoint_id bytea primary key
        constraint clients_endpoint_id_length check (octet_length(endpoint_id) = 32),
    label text,
    enabled boolean not null default true,
    created_at timestamptz not null default now(),
    last_seen_at timestamptz
);

create index clients_enabled_idx on clients(enabled);
