/*
  crates/aiqiezi-server/src/media.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use std::path::{Path, PathBuf};

use anyhow::{bail, Context};
use iroh::{Endpoint, EndpointId};
use iroh_blobs::api::blobs::BlobStatus;
use iroh_blobs::api::downloader::Downloader;
use iroh_blobs::api::tags::TagInfo;
use iroh_blobs::api::Store;
use iroh_blobs::store::fs::options::Options;
use iroh_blobs::store::fs::FsStore;
use iroh_blobs::{BlobsProtocol, Hash, HashAndFormat};
use n0_future::StreamExt;

/// The content-addressed iroh-blobs store used for media data.
#[derive(Clone)]
pub struct MediaStore {
    _fs: FsStore,
    store: Store,
    dir: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaHealth {
    Ok,
    Unavailable,
}

impl MediaHealth {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Unavailable => "unavailable",
        }
    }
}

impl MediaStore {
    /// Load the media store with the flat layout.
    #[cfg(test)]
    pub async fn load(media_dir: &Path) -> anyhow::Result<Self> {
        Self::load_with_shard_depth(media_dir, 0).await
    }

    /// Load the media store with an explicit blob shard depth.
    ///
    /// Depth `0` is the historical flat layout. Depth `2` stores blobs at
    /// `media/data/ab/cd/<hash>.data`. The depth must match the on-disk
    /// layout; use the same value that was used for migration.
    pub async fn load_with_shard_depth(media_dir: &Path, shard_depth: u8) -> anyhow::Result<Self> {
        std::fs::create_dir_all(media_dir)
            .with_context(|| format!("create media directory {}", media_dir.display()))?;
        let options = Options::new_sharded(media_dir, shard_depth);
        let fs = FsStore::load_with_opts(media_dir.join("blobs.db"), options)
            .await
            .context("load media blob store")?;
        let store: Store = (*fs).clone();
        Ok(Self {
            _fs: fs,
            store,
            dir: media_dir.to_path_buf(),
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn protocol(&self) -> BlobsProtocol {
        BlobsProtocol::new(&self.store, None)
    }

    pub async fn check(&self) -> MediaHealth {
        match self.store.blobs().status(Hash::EMPTY).await {
            Ok(_) => MediaHealth::Ok,
            Err(error) => {
                tracing::warn!("media store health check failed: {error:#}");
                MediaHealth::Unavailable
            }
        }
    }

    pub async fn tags(&self) -> anyhow::Result<Vec<TagInfo>> {
        let mut stream = self.store.tags().list().await.context("list blob tags")?;
        let mut tags = Vec::new();
        while let Some(tag) = stream.next().await {
            tags.push(tag.context("read blob tag")?);
        }
        tags.sort_by(|left, right| left.name.0.cmp(&right.name.0));
        Ok(tags)
    }

    pub async fn blob_status(&self, hash: Hash) -> anyhow::Result<BlobStatus> {
        self.store
            .blobs()
            .status(hash)
            .await
            .context("check blob status")
    }

    pub async fn stored_blob_hashes(&self) -> anyhow::Result<Vec<Hash>> {
        self.store
            .blobs()
            .list()
            .hashes()
            .await
            .context("list stored blobs")
    }

    pub async fn complete_size(&self, hash: Hash) -> anyhow::Result<Option<u64>> {
        match self
            .store
            .blobs()
            .status(hash)
            .await
            .context("check blob status")?
        {
            BlobStatus::Complete { size } => Ok(Some(size)),
            _ => Ok(None),
        }
    }

    pub async fn verify_blob(&self, hash: Hash, expected_size: u64) -> anyhow::Result<()> {
        match self.complete_size(hash).await? {
            Some(size) if size == expected_size => Ok(()),
            Some(size) => bail!("blob size mismatch: expected {expected_size}, got {size}"),
            None => bail!("blob is not complete"),
        }
    }

    pub async fn ensure_tag(&self, hash: Hash) -> anyhow::Result<()> {
        self.store
            .tags()
            .set(format!("blob:{}", hash.to_hex()), HashAndFormat::raw(hash))
            .await
            .context("create persistent blob tag")?;
        Ok(())
    }

    pub fn downloader(&self, endpoint: &Endpoint) -> Downloader {
        self.store.downloader(endpoint)
    }

    #[cfg(test)]
    pub async fn download_from_providers(
        &self,
        endpoint: &Endpoint,
        hash: Hash,
        providers: Vec<EndpointId>,
    ) -> anyhow::Result<()> {
        let downloader = self.downloader(endpoint);
        self.download_with(&downloader, hash, providers).await
    }

    pub async fn download_with(
        &self,
        downloader: &Downloader,
        hash: Hash,
        providers: Vec<EndpointId>,
    ) -> anyhow::Result<()> {
        // A Vec implements ContentDiscovery in iteration order, so the caller's
        // preferred provider (usually created_by) is tried first. The downloader
        // falls through to the remaining providers if that one is offline or
        // does not have the blob.
        downloader
            .download(hash, providers)
            .await
            .context("download blob from importing clients")?;
        Ok(())
    }

    pub async fn shutdown(&self) {
        if let Err(error) = self.store.shutdown().await {
            tracing::warn!("media store shutdown failed: {error:#}");
        }
    }

    #[cfg(test)]
    pub fn store(&self) -> &Store {
        &self.store
    }
}

#[cfg(test)]
mod tests {
    use super::MediaStore;
    use iroh::address_lookup::memory::MemoryLookup;
    use iroh::endpoint::presets;
    use iroh::protocol::Router;
    use iroh::{Endpoint, RelayMode};
    use iroh_blobs::api::Store;
    use iroh_blobs::store::fs::FsStore;
    use iroh_blobs::BlobsProtocol;
    use std::net::SocketAddr;
    use std::time::Duration;

    async fn endpoint_with_lookup(lookup: Option<MemoryLookup>) -> Endpoint {
        let mut builder = Endpoint::builder(presets::Minimal)
            .relay_mode(RelayMode::Disabled)
            .bind_addr("127.0.0.1:0".parse::<SocketAddr>().unwrap())
            .unwrap();
        if let Some(lookup) = lookup {
            builder = builder.address_lookup(lookup);
        }
        builder.bind().await.unwrap()
    }

    #[tokio::test]
    async fn store_adds_and_tags_blobs() {
        let dir = tempfile::tempdir().unwrap();
        let media = MediaStore::load(dir.path()).await.unwrap();
        let tag = media.store.blobs().add_slice(b"hello").await.unwrap();
        assert!(tag.hash.to_hex().len() == 64);

        media.ensure_tag(tag.hash).await.unwrap();
        assert!(media
            .store
            .tags()
            .get(format!("blob:{}", tag.hash.to_hex()))
            .await
            .unwrap()
            .is_some());
    }

    #[tokio::test]
    async fn sharded_store_writes_blob_under_shard_directories() {
        let dir = tempfile::tempdir().unwrap();
        let media = MediaStore::load_with_shard_depth(dir.path(), 2)
            .await
            .unwrap();
        let data = vec![7u8; 64 * 1024];
        let tag = media.store.blobs().add_slice(&data).await.unwrap();
        media.ensure_tag(tag.hash).await.unwrap();

        let hex = tag.hash.to_hex().to_string();
        let expected = dir
            .path()
            .join("data")
            .join(&hex[0..2])
            .join(&hex[2..4])
            .join(format!("{hex}.data"));
        assert!(expected.exists(), "sharded blob file was not created");
        assert_eq!(
            media.complete_size(tag.hash).await.unwrap(),
            Some(data.len() as u64)
        );
    }

    #[tokio::test]
    async fn downloader_pulls_from_a_provider() {
        let client_dir = tempfile::tempdir().unwrap();
        let server_dir = tempfile::tempdir().unwrap();
        let client_fs = FsStore::load(client_dir.path()).await.unwrap();
        let client_store: Store = (*client_fs).clone();
        let client_tag = client_store
            .blobs()
            .add_slice(b"from client")
            .await
            .unwrap();

        let lookup = MemoryLookup::new();
        let client = endpoint_with_lookup(None).await;
        let server = endpoint_with_lookup(Some(lookup.clone())).await;
        lookup.add_endpoint_info(client.addr());
        tokio::time::sleep(Duration::from_millis(250)).await;

        let client_router = Router::builder(client.clone())
            .accept(iroh_blobs::ALPN, BlobsProtocol::new(&client_store, None))
            .spawn();

        let server_media = MediaStore::load(server_dir.path()).await.unwrap();
        tokio::time::timeout(
            Duration::from_secs(30),
            server_media.download_from_providers(&server, client_tag.hash, vec![client.id()]),
        )
        .await
        .expect("blob download timed out")
        .unwrap();
        assert_eq!(
            server_media.complete_size(client_tag.hash).await.unwrap(),
            Some(11)
        );

        client_router.shutdown().await.unwrap();
        client.close().await;
        server.close().await;
    }

    #[tokio::test]
    async fn downloader_tries_providers_in_order_and_falls_back() {
        let first_dir = tempfile::tempdir().unwrap();
        let second_dir = tempfile::tempdir().unwrap();
        let server_dir = tempfile::tempdir().unwrap();
        let first_fs = FsStore::load(first_dir.path()).await.unwrap();
        let first_store: Store = (*first_fs).clone();
        let second_fs = FsStore::load(second_dir.path()).await.unwrap();
        let second_store: Store = (*second_fs).clone();
        let second_tag = second_store
            .blobs()
            .add_slice(b"fallback provider")
            .await
            .unwrap();

        let lookup = MemoryLookup::new();
        let first = endpoint_with_lookup(None).await;
        let second = endpoint_with_lookup(None).await;
        let server = endpoint_with_lookup(Some(lookup.clone())).await;
        lookup.add_endpoint_info(first.addr());
        lookup.add_endpoint_info(second.addr());
        tokio::time::sleep(Duration::from_millis(250)).await;

        let first_router = Router::builder(first.clone())
            .accept(iroh_blobs::ALPN, BlobsProtocol::new(&first_store, None))
            .spawn();
        let second_router = Router::builder(second.clone())
            .accept(iroh_blobs::ALPN, BlobsProtocol::new(&second_store, None))
            .spawn();

        let server_media = MediaStore::load(server_dir.path()).await.unwrap();
        tokio::time::timeout(
            Duration::from_secs(30),
            server_media.download_from_providers(
                &server,
                second_tag.hash,
                vec![first.id(), second.id()],
            ),
        )
        .await
        .expect("blob download timed out")
        .unwrap();
        assert_eq!(
            server_media.complete_size(second_tag.hash).await.unwrap(),
            Some(17)
        );

        first_router.shutdown().await.unwrap();
        second_router.shutdown().await.unwrap();
        first.close().await;
        second.close().await;
        server.close().await;
    }
}
