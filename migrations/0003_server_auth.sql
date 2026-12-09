-- migrations/0003_server_auth.sql
-- Copyright 2026 aiqiezi. All rights reserved.
-- Use of this source code is governed by the AGPL-3.0
-- license that can be found in the LICENSE file.

create table server_auth (
    singleton boolean primary key default true
        constraint server_auth_singleton check (singleton),
    password_hash text not null
        constraint server_auth_password_hash_not_empty
        check (length(password_hash) > 0),
    must_change_password boolean not null,
    revision bigint not null default 0,
    updated_at timestamptz not null default now()
);
