-- migrations/0002_assets.sql
-- Copyright 2026 aiqiezi. All rights reserved.
-- Use of this source code is governed by the AGPL-3.0
-- license that can be found in the LICENSE file.

create table assets (
    id uuid primary key,
    content_hash bytea not null unique,
    size_bytes bigint not null check (size_bytes >= 0),
    mime_type text,
    created_by bytea not null,
    created_at timestamptz not null default now(),
    storage_status text not null default 'pending'
        constraint assets_storage_status_check
        check (storage_status in (
            'pending',
            'downloading',
            'complete',
            'failed',
            'missing'
        )),
    downloaded_at timestamptz,
    download_attempts integer not null default 0,
    next_attempt_at timestamptz,
    last_error text,
    constraint assets_content_hash_length
        check (octet_length(content_hash) = 32),
    constraint assets_created_by_length
        check (octet_length(created_by) = 32)
);

create index assets_download_queue_idx
on assets (next_attempt_at)
where storage_status in ('pending', 'failed', 'missing');
