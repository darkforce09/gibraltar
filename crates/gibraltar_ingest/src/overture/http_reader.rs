//! Asynchronous HTTP Range `AsyncFileReader` for cloud-native Overture Maps GeoParquet files.

use std::ops::Range;
use std::sync::Arc;

use bytes::Bytes;
use futures::FutureExt;
use futures::future::BoxFuture;
use parquet::arrow::arrow_reader::ArrowReaderOptions;
use parquet::arrow::async_reader::AsyncFileReader;
use parquet::errors::{ParquetError, Result as ParquetResult};
use parquet::file::metadata::{ParquetMetaData, ParquetMetaDataReader};
use reqwest::Client;
use reqwest::header::RANGE;

/// Pure-Rust HTTP Range `AsyncFileReader` for cloud-native Overture Maps GeoParquet files.
/// Fetches only the Parquet footer and the exact row-group column chunks intersecting Gibraltar.
#[derive(Clone)]
pub(crate) struct HttpRangeParquetReader {
    client: Client,
    url: String,
    content_length: u64,
    cached_metadata: Option<Arc<ParquetMetaData>>,
}

impl HttpRangeParquetReader {
    pub(crate) async fn open(client: Client, url: String) -> ParquetResult<Self> {
        let resp = client
            .head(&url)
            .send()
            .await
            .map_err(|e| ParquetError::External(Box::new(e)))?;
        if !resp.status().is_success() {
            return Err(ParquetError::General(format!(
                "HEAD `{url}` returned HTTP {}",
                resp.status()
            )));
        }
        let content_length = resp
            .headers()
            .get(reqwest::header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or_else(|| {
                ParquetError::General(format!("HEAD `{url}` missing Content-Length header"))
            })?;

        Ok(Self {
            client,
            url,
            content_length,
            cached_metadata: None,
        })
    }

    async fn fetch_range_static(
        client: Client,
        url: String,
        range: Range<u64>,
    ) -> ParquetResult<Bytes> {
        if range.start >= range.end {
            return Ok(Bytes::new());
        }
        let header_val = format!("bytes={}-{}", range.start, range.end - 1);
        let resp = client
            .get(&url)
            .header(RANGE, header_val)
            .send()
            .await
            .map_err(|e| ParquetError::External(Box::new(e)))?;
        if !resp.status().is_success() && resp.status() != reqwest::StatusCode::PARTIAL_CONTENT {
            return Err(ParquetError::General(format!(
                "GET Range `{url}` returned HTTP {}",
                resp.status()
            )));
        }
        resp.bytes()
            .await
            .map_err(|e| ParquetError::External(Box::new(e)))
    }
}

impl AsyncFileReader for HttpRangeParquetReader {
    fn get_bytes(&mut self, range: Range<u64>) -> BoxFuture<'_, ParquetResult<Bytes>> {
        let client = self.client.clone();
        let url = self.url.clone();
        async move { Self::fetch_range_static(client, url, range).await }.boxed()
    }

    fn get_byte_ranges(
        &mut self,
        ranges: Vec<Range<u64>>,
    ) -> BoxFuture<'_, ParquetResult<Vec<Bytes>>> {
        let client = self.client.clone();
        let url = self.url.clone();
        async move {
            let futs = ranges
                .into_iter()
                .map(|r| Self::fetch_range_static(client.clone(), url.clone(), r));
            futures::future::try_join_all(futs).await
        }
        .boxed()
    }

    fn get_metadata<'a>(
        &'a mut self,
        _options: Option<&'a ArrowReaderOptions>,
    ) -> BoxFuture<'a, ParquetResult<Arc<ParquetMetaData>>> {
        async move {
            if let Some(meta) = &self.cached_metadata {
                return Ok(Arc::clone(meta));
            }
            let file_size = self.content_length;
            let meta = ParquetMetaDataReader::new()
                .with_prefetch_hint(Some(128 * 1024))
                .load_and_finish(&mut *self, file_size)
                .await?;
            let arc = Arc::new(meta);
            self.cached_metadata = Some(Arc::clone(&arc));
            Ok(arc)
        }
        .boxed()
    }
}
