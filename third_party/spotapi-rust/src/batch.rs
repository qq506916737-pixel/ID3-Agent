//! Bounded-concurrency ordered batch reads isolating per-item errors.

use crate::errors::{Result, SpotApiError};
use crate::models::extras::BatchItem;
use futures::{stream, StreamExt};
use std::future::Future;

/// Execute `fetch` over `values` with at most `concurrency` in-flight tasks, preserving input order.
pub async fn fetch_many<T, F, Fut>(
    values: &[String],
    concurrency: usize,
    fetch: F,
) -> Result<Vec<BatchItem<T>>>
where
    F: Fn(String) -> Fut + Send + Sync,
    Fut: Future<Output = Result<T>> + Send,
    T: Send,
{
    if concurrency == 0 {
        return Err(SpotApiError::invalid(
            "concurrency must be a positive integer",
        ));
    }
    let fetch_ref = &fetch;
    let mut indexed: Vec<BatchItem<T>> = stream::iter(values.iter().cloned().enumerate())
        .map(|(index, input)| async move {
            let result = fetch_ref(input.clone()).await;
            BatchItem {
                index,
                input,
                result,
            }
        })
        .buffer_unordered(concurrency)
        .collect()
        .await;
    indexed.sort_by_key(|item| item.index);
    Ok(indexed)
}
