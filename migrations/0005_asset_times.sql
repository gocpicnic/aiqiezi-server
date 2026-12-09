-- migrations/0005_asset_times.sql
-- Copyright 2026 aiqiezi. All rights reserved.
-- Use of this source code is governed by the AGPL-3.0
-- license that can be found in the LICENSE file.

alter table assets
    add column captured_at timestamptz,
    add column captured_at_source text,
    add column captured_at_offset_minutes smallint,
    add column source_created_at timestamptz,
    add column source_modified_at timestamptz;

alter table assets
    add constraint assets_captured_at_source_check
    check (
        captured_at_source is null or
        captured_at_source in ('exif', 'video', 'unknown')
    );

update assets a
set source_created_at = v.min_created,
    source_modified_at = v.min_modified
from (
    select asset_id,
           min(source_created_at) filter (where source_created_at is not null) as min_created,
           min(source_modified_at) filter (where source_modified_at is not null) as min_modified
    from vfs_nodes
    where asset_id is not null
    group by asset_id
) v
where a.id = v.asset_id;

alter table vfs_nodes
    drop column source_created_at,
    drop column source_modified_at;

alter table assets
    add column search_time timestamptz generated always as (
        coalesce(captured_at, source_created_at, source_modified_at, created_at)
    ) stored,
    add column time_source text generated always as (
        case
            when captured_at is not null then 'captured_at'
            when source_created_at is not null then 'source_created_at'
            when source_modified_at is not null then 'source_modified_at'
            else 'created_at'
        end
    ) stored;

create index assets_search_time_idx on assets (search_time, id);
