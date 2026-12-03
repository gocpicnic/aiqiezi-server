-- migrations/0003_asset_storage_status.sql
-- Copyright 2026 aiqiezi. All rights reserved.
-- Use of this source code is governed by the AGPL-3.0
-- license that can be found in the LICENSE file.

alter table assets
    add column storage_status text not null default 'complete'
        constraint assets_storage_status_check
        check (storage_status in ('complete', 'missing')),
    add column downloaded_at timestamptz;

update assets
set downloaded_at = created_at
where downloaded_at is null;
