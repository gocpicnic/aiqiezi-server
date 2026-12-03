-- migrations/0004_asset_download_queue.sql
-- Copyright 2026 aiqiezi. All rights reserved.
-- Use of this source code is governed by the AGPL-3.0
-- license that can be found in the LICENSE file.

alter table assets
    drop constraint assets_storage_status_check;

alter table assets
    add constraint assets_storage_status_check
        check (storage_status in (
            'pending',
            'downloading',
            'complete',
            'failed',
            'missing'
        )),
    alter column storage_status set default 'pending',
    add column download_attempts integer not null default 0,
    add column next_attempt_at timestamptz,
    add column last_error text;

create index assets_download_queue_idx
on assets (next_attempt_at)
where storage_status in ('pending', 'failed', 'missing');
