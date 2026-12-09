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

create table vfs_nodes (
    id uuid primary key,
    parent_id uuid references vfs_nodes(id) on delete restrict,
    name text not null,
    kind text not null check (kind in ('file', 'folder')),
    asset_id uuid references assets(id) on delete restrict,
    source_created_at timestamptz,
    source_modified_at timestamptz,
    deleted boolean not null default false,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    constraint vfs_nodes_name_not_empty check (length(name) > 0),
    constraint vfs_nodes_file_has_asset check (
        (kind = 'file' and asset_id is not null) or
        (kind = 'folder' and asset_id is null)
    )
);

create unique index vfs_nodes_parent_name_active
on vfs_nodes (
    (coalesce(parent_id, '00000000-0000-0000-0000-000000000000'::uuid)),
    name
)
where not deleted;

create index vfs_nodes_parent_id_idx on vfs_nodes(parent_id);
create index vfs_nodes_asset_id_idx on vfs_nodes(asset_id);
