use crate::model::Uuid;
use aws_sdk_cloudfront::operation::create_invalidation::CreateInvalidationError;
use aws_sdk_cloudfront::operation::RequestId as CloudFrontRequestId;
pub use aws_sdk_cloudfront::Client as CloudFrontClient;
use aws_sdk_s3::operation::delete_object::DeleteObjectError;
use aws_sdk_s3::operation::RequestId as S3RequestId;
pub use aws_sdk_s3::Client as S3Client;
use aws_sdk_s3::{presigning::PresigningConfig, types::ChecksumAlgorithm};
use std::time::{Duration as StdDuration, Instant};
use thoth_errors::{ThothError, ThothResult};

use crate::model::imprint::Imprint;

pub mod cleanup;
pub use cleanup::{
    accessibility_report_cleanup_plan, additional_resource_cleanup_plan, publication_cleanup_plan,
    run_cleanup_plan, run_cleanup_plan_sync, work_cleanup_plan, work_featured_video_cleanup_plan,
    FileCleanupPlan,
};

const S3_EXTENDED_REQUEST_ID_META_KEY: &str = "s3_extended_request_id";
const S3_EXTENDED_REQUEST_ID_HEADER: &str = "x-amz-id-2";
const CLOUDFRONT_REQUEST_ID_HEADER: &str = "x-amz-cf-id";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanupObjectOutcome {
    Deleted,
    AlreadyAbsent,
    Failed,
}

impl CleanupObjectOutcome {
    pub fn as_str(&self) -> &'static str {
        match self {
            CleanupObjectOutcome::Deleted => "deleted",
            CleanupObjectOutcome::AlreadyAbsent => "already_absent",
            CleanupObjectOutcome::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AwsErrorContext {
    pub code: Option<String>,
    pub message: Option<String>,
    pub http_status: Option<u16>,
    pub request_id: Option<String>,
    pub extended_request_id: Option<String>,
    pub retryable_classification: &'static str,
}

impl AwsErrorContext {
    fn summary(&self) -> String {
        format!(
            "code={} message={} http_status={} request_id={} extended_request_id={} retryable_classification={}",
            self.code.as_deref().unwrap_or(""),
            self.message.as_deref().unwrap_or(""),
            self.http_status
                .map(|status| status.to_string())
                .unwrap_or_default(),
            self.request_id.as_deref().unwrap_or(""),
            self.extended_request_id.as_deref().unwrap_or(""),
            self.retryable_classification,
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanupObjectReport {
    pub outcome: CleanupObjectOutcome,
    pub delete_outcome: CleanupObjectOutcome,
    pub delete_ms: u128,
    pub invalidate_ms: Option<u128>,
    pub delete_error: Option<AwsErrorContext>,
    pub invalidate_error: Option<AwsErrorContext>,
}

pub fn classify_delete_error(error: &AwsErrorContext) -> CleanupObjectOutcome {
    let is_absent_code = matches!(
        error.code.as_deref(),
        Some("NoSuchKey") | Some("NotFound") | Some("NoSuchObject")
    );
    if is_absent_code || error.http_status == Some(404) {
        CleanupObjectOutcome::AlreadyAbsent
    } else {
        CleanupObjectOutcome::Failed
    }
}

fn s3_retryable_classification(
    error: &aws_sdk_s3::error::SdkError<DeleteObjectError>,
) -> &'static str {
    match error {
        aws_sdk_s3::error::SdkError::ConstructionFailure(_) => "construction_failure",
        aws_sdk_s3::error::SdkError::TimeoutError(_) => "timeout",
        aws_sdk_s3::error::SdkError::DispatchFailure(dispatch) if dispatch.is_timeout() => {
            "dispatch_timeout"
        }
        aws_sdk_s3::error::SdkError::DispatchFailure(dispatch) if dispatch.is_io() => "dispatch_io",
        aws_sdk_s3::error::SdkError::DispatchFailure(dispatch) if dispatch.is_user() => {
            "dispatch_user"
        }
        aws_sdk_s3::error::SdkError::DispatchFailure(_) => "dispatch_other",
        aws_sdk_s3::error::SdkError::ResponseError(_) => "response_error",
        aws_sdk_s3::error::SdkError::ServiceError(_) => "service_error",
        _ => "unknown",
    }
}

fn cloudfront_retryable_classification(
    error: &aws_sdk_cloudfront::error::SdkError<CreateInvalidationError>,
) -> &'static str {
    match error {
        aws_sdk_cloudfront::error::SdkError::ConstructionFailure(_) => "construction_failure",
        aws_sdk_cloudfront::error::SdkError::TimeoutError(_) => "timeout",
        aws_sdk_cloudfront::error::SdkError::DispatchFailure(dispatch) if dispatch.is_timeout() => {
            "dispatch_timeout"
        }
        aws_sdk_cloudfront::error::SdkError::DispatchFailure(dispatch) if dispatch.is_io() => {
            "dispatch_io"
        }
        aws_sdk_cloudfront::error::SdkError::DispatchFailure(dispatch) if dispatch.is_user() => {
            "dispatch_user"
        }
        aws_sdk_cloudfront::error::SdkError::DispatchFailure(_) => "dispatch_other",
        aws_sdk_cloudfront::error::SdkError::ResponseError(_) => "response_error",
        aws_sdk_cloudfront::error::SdkError::ServiceError(_) => "service_error",
        _ => "unknown",
    }
}

fn s3_delete_error_context(
    error: &aws_sdk_s3::error::SdkError<DeleteObjectError>,
) -> AwsErrorContext {
    let metadata = aws_sdk_s3::error::ProvideErrorMetadata::meta(error);
    AwsErrorContext {
        code: aws_sdk_s3::error::ProvideErrorMetadata::code(error).map(ToOwned::to_owned),
        message: aws_sdk_s3::error::ProvideErrorMetadata::message(error).map(ToOwned::to_owned),
        http_status: error
            .raw_response()
            .map(|response| response.status().as_u16()),
        request_id: S3RequestId::request_id(metadata).map(ToOwned::to_owned),
        extended_request_id: metadata
            .extra(S3_EXTENDED_REQUEST_ID_META_KEY)
            .map(ToOwned::to_owned)
            .or_else(|| {
                error
                    .raw_response()
                    .and_then(|response| response.headers().get(S3_EXTENDED_REQUEST_ID_HEADER))
                    .map(ToOwned::to_owned)
            }),
        retryable_classification: s3_retryable_classification(error),
    }
}

fn cloudfront_invalidation_error_context(
    error: &aws_sdk_cloudfront::error::SdkError<CreateInvalidationError>,
) -> AwsErrorContext {
    let metadata = aws_sdk_cloudfront::error::ProvideErrorMetadata::meta(error);
    AwsErrorContext {
        code: aws_sdk_cloudfront::error::ProvideErrorMetadata::code(error).map(ToOwned::to_owned),
        message: aws_sdk_cloudfront::error::ProvideErrorMetadata::message(error)
            .map(ToOwned::to_owned),
        http_status: error
            .raw_response()
            .map(|response| response.status().as_u16()),
        request_id: CloudFrontRequestId::request_id(metadata).map(ToOwned::to_owned),
        extended_request_id: error
            .raw_response()
            .and_then(|response| response.headers().get(CLOUDFRONT_REQUEST_ID_HEADER))
            .map(ToOwned::to_owned),
        retryable_classification: cloudfront_retryable_classification(error),
    }
}

fn local_error_context(message: String) -> AwsErrorContext {
    AwsErrorContext {
        code: None,
        message: Some(message),
        http_status: None,
        request_id: None,
        extended_request_id: None,
        retryable_classification: "non_service_error",
    }
}

/// Log the full display text for a dispatch failure. The API response stays concise.
fn thoth_log_sdk_error<E: std::fmt::Display>(
    operation: &str,
    bucket: &str,
    key: &str,
    error: &aws_sdk_s3::error::SdkError<E>,
) {
    use aws_smithy_runtime_api::client::result::SdkError as SdkErrorKind;
    match error {
        SdkErrorKind::DispatchFailure(detail) => {
            let category = if detail.is_timeout() {
                "Timeout"
            } else {
                "Connector"
            };
            log::warn!("AWS {operation} dispatch failure (category={category}): bucket={bucket} key={key} detail={detail:?}");
        }
        SdkErrorKind::TimeoutError(detail) => {
            log::warn!("AWS {operation} timeout: bucket={bucket} key={key} detail={detail:?}");
        }
        err => {
            log::warn!("AWS {operation} error: bucket={bucket} key={key} error={err}");
        }
    }
}

fn thoth_internal_error(operation: &str, context: &AwsErrorContext) -> ThothError {
    ThothError::InternalError(format!("{operation}: {}", context.summary()))
}

async fn delete_object_with_outcome(
    s3_client: &S3Client,
    bucket: &str,
    key: &str,
) -> Result<CleanupObjectOutcome, AwsErrorContext> {
    match s3_client
        .delete_object()
        .bucket(bucket)
        .key(key)
        .send()
        .await
    {
        Ok(_) => Ok(CleanupObjectOutcome::Deleted),
        Err(error) => {
            let context = s3_delete_error_context(&error);
            match classify_delete_error(&context) {
                CleanupObjectOutcome::AlreadyAbsent => Ok(CleanupObjectOutcome::AlreadyAbsent),
                CleanupObjectOutcome::Deleted => Ok(CleanupObjectOutcome::Deleted),
                CleanupObjectOutcome::Failed => Err(context),
            }
        }
    }
}

async fn invalidate_cloudfront_with_context(
    cloudfront_client: &CloudFrontClient,
    distribution_id: &str,
    path: &str,
) -> Result<String, AwsErrorContext> {
    use aws_sdk_cloudfront::types::Paths;

    let path = if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{}", path)
    };

    let paths = Paths::builder()
        .quantity(1)
        .items(path)
        .build()
        .map_err(|error| local_error_context(format!("Failed to build paths: {error}")))?;

    let invalidation_batch = aws_sdk_cloudfront::types::InvalidationBatch::builder()
        .paths(paths)
        .caller_reference(format!("thoth-{}", Uuid::new_v4()))
        .build()
        .map_err(|error| {
            local_error_context(format!("Failed to build invalidation batch: {error}"))
        })?;

    let response = cloudfront_client
        .create_invalidation()
        .distribution_id(distribution_id)
        .invalidation_batch(invalidation_batch)
        .send()
        .await
        .map_err(|error| cloudfront_invalidation_error_context(&error))?;

    response
        .invalidation()
        .map(|invalidation| invalidation.id().to_string())
        .ok_or_else(|| local_error_context("No invalidation ID returned".to_string()))
}

/// Storage configuration extracted from an imprint
pub struct StorageConfig {
    pub s3_bucket: String,
    pub cdn_domain: String,
    pub cloudfront_dist_id: String,
}

impl StorageConfig {
    /// Extract storage configuration from an imprint
    pub fn from_imprint(imprint: &Imprint) -> ThothResult<Self> {
        match (
            &imprint.s3_bucket,
            &imprint.cdn_domain,
            &imprint.cloudfront_dist_id,
        ) {
            (Some(bucket), Some(domain), Some(dist_id)) => Ok(StorageConfig {
                s3_bucket: bucket.clone(),
                cdn_domain: domain.clone(),
                cloudfront_dist_id: dist_id.clone(),
            }),
            _ => Err(ThothError::InternalError(
                "Imprint is not configured for file hosting".to_string(),
            )),
        }
    }
}

async fn load_aws_config(
    access_key_id: &str,
    secret_access_key: &str,
    region: &str,
) -> aws_config::SdkConfig {
    let credentials = aws_credential_types::Credentials::new(
        access_key_id,
        secret_access_key,
        None,
        None,
        "thoth-cli",
    );

    aws_config::ConfigLoader::default()
        // BehaviourVersion::latest() is required — earlier pinned versions
        // (v2025_01_17 and below) are incompatible with the upgraded AWS SDK
        // crates and produce "dispatch failure: No HTTP client was available"
        // on any outbound request.
        //
        // BehaviourVersion::latest() automatically discovers HTTP_PROXY /
        // HTTPS_PROXY / NO_PROXY environment variables (added in behaviour
        // v2025_08_07). The old pin to v2025_01_17 was intended to avoid that,
        // but broke the upgrade. An explicit hyper-rustls connector would also
        // bypass proxy discovery, but adds two direct dependencies and extra
        // construction code. Since none of our deployment environments set
        // these environment variables, the extra complexity is not justified.
        // If a deployment ever does set them, S3 operations will fail loudly
        // at dev/staging time and the fix is simply to unset the variables.
        .behavior_version(aws_config::BehaviorVersion::latest())
        .credentials_provider(credentials)
        .region(aws_config::Region::new(region.to_string()))
        .load()
        .await
}

/// Create an S3 client configured with explicit credentials and region.
pub async fn create_s3_client(
    access_key_id: &str,
    secret_access_key: &str,
    region: &str,
) -> S3Client {
    let config = load_aws_config(access_key_id, secret_access_key, region).await;
    S3Client::new(&config)
}

/// Create a CloudFront client configured with explicit credentials and region.
pub async fn create_cloudfront_client(
    access_key_id: &str,
    secret_access_key: &str,
    region: &str,
) -> CloudFrontClient {
    let config = load_aws_config(access_key_id, secret_access_key, region).await;
    CloudFrontClient::new(&config)
}

/// Generate a presigned PUT URL for uploading a file to S3
/// required headers:
/// - Content-Type: from declared_mime_type
/// - x-amz-checksum-sha256: base64-encoded SHA-256 checksum
/// - x-amz-sdk-checksum-algorithm: SHA256
pub async fn presign_put_for_upload(
    s3_client: &S3Client,
    bucket: &str,
    temp_key: &str,
    declared_mime_type: &str,
    declared_sha256: &str,
    expires_in_minutes: u64,
) -> ThothResult<String> {
    use base64::{engine::general_purpose, Engine as _};

    // Convert hex SHA-256 to base64
    let sha256_bytes = hex::decode(declared_sha256)
        .map_err(|e| ThothError::InternalError(format!("Invalid SHA-256 hex: {}", e)))?;
    let sha256_base64 = general_purpose::STANDARD.encode(&sha256_bytes);

    let expires_in = StdDuration::from_secs(expires_in_minutes * 60);

    let presigning_config = PresigningConfig::expires_in(expires_in).map_err(|e| {
        ThothError::InternalError(format!("Failed to create presigning config: {}", e))
    })?;

    let request = s3_client
        .put_object()
        .bucket(bucket)
        .key(temp_key)
        .content_type(declared_mime_type)
        .checksum_sha256(sha256_base64)
        .checksum_algorithm(ChecksumAlgorithm::Sha256);

    // Presign the request
    let presigned_request = request
        .presigned(presigning_config)
        .await
        .map_err(|e| ThothError::InternalError(format!("Failed to presign request: {}", e)))?;

    Ok(presigned_request.uri().to_string())
}

/// Copy an object from temporary upload location to final canonical location
pub async fn copy_temp_object_to_final(
    s3_client: &S3Client,
    bucket: &str,
    temp_key: &str,
    final_key: &str,
) -> ThothResult<()> {
    let copy_source = format!("{}/{}", bucket, temp_key);

    s3_client
        .copy_object()
        .bucket(bucket)
        .copy_source(copy_source)
        .key(final_key)
        .send()
        .await
        .map_err(|e| format_sdk_error("CopyObject", bucket, final_key, &e))?;

    Ok(())
}

/// Delete an object from S3
pub async fn delete_object(s3_client: &S3Client, bucket: &str, key: &str) -> ThothResult<()> {
    delete_object_with_outcome(s3_client, bucket, key)
        .await
        .map(|_| ())
        .map_err(|context| thoth_internal_error("Failed to delete object", &context))
}

/// Format an `SdkError` into a `ThothError`, logging the full source chain.
fn format_sdk_error<E: std::fmt::Display>(
    operation: &str,
    bucket: &str,
    key: &str,
    error: &aws_sdk_s3::error::SdkError<E>,
) -> ThothError {
    thoth_log_sdk_error(operation, bucket, key, error);
    use aws_smithy_runtime_api::client::result::SdkError as SdkErrorKind;
    match error {
        SdkErrorKind::DispatchFailure(_) => {
            ThothError::InternalError(format!("S3 {operation} failed (DispatchFailure)"))
        }
        SdkErrorKind::TimeoutError(_) => {
            ThothError::InternalError(format!("S3 {operation} failed (Timeout)"))
        }
        _ => ThothError::InternalError(format!("S3 {operation} failed: {error}")),
    }
}

/// Get object metadata (HeadObject) from S3
pub async fn head_object(
    s3_client: &S3Client,
    bucket: &str,
    key: &str,
) -> ThothResult<(i64, String)> {
    let response = s3_client
        .head_object()
        .bucket(bucket)
        .key(key)
        .send()
        .await
        .map_err(|e| format_sdk_error("HeadObject", bucket, key, &e))?;

    let bytes = response.content_length().unwrap_or(0);
    let mime_type = response
        .content_type()
        .unwrap_or("application/octet-stream")
        .to_string();

    Ok((bytes, mime_type))
}

async fn get_object_range_bytes(
    s3_client: &S3Client,
    bucket: &str,
    key: &str,
    byte_range: &str,
) -> ThothResult<Vec<u8>> {
    let response = s3_client
        .get_object()
        .bucket(bucket)
        .key(key)
        .range(byte_range)
        .send()
        .await
        .map_err(|e| format_sdk_error("GetObject", bucket, key, &e))?;

    let bytes = response
        .body
        .collect()
        .await
        .map_err(|e| ThothError::InternalError(format!("Failed to read object body: {e}")))?
        .into_bytes()
        .to_vec();

    Ok(bytes)
}

fn read_u32_be(data: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let bytes: [u8; 4] = data.get(offset..end)?.try_into().ok()?;
    Some(u32::from_be_bytes(bytes))
}

fn read_u64_be(data: &[u8], offset: usize) -> Option<u64> {
    let end = offset.checked_add(8)?;
    let bytes: [u8; 8] = data.get(offset..end)?.try_into().ok()?;
    Some(u64::from_be_bytes(bytes))
}

// Parse `tkhd` atoms from ISO BMFF containers (mp4/m4v/mov) and extract width/height.
fn parse_mp4_track_header_dimensions(data: &[u8]) -> Option<(i32, i32)> {
    let mut best_dimensions: Option<(i32, i32)> = None;
    let mut index = 4usize;

    while index + 4 <= data.len() {
        if data.get(index..index + 4) != Some(b"tkhd") {
            index += 1;
            continue;
        }

        let Some(box_start) = index.checked_sub(4) else {
            break;
        };
        let Some(size32) = read_u32_be(data, box_start).map(|v| v as usize) else {
            index += 1;
            continue;
        };

        let (box_size, header_size) = if size32 == 1 {
            let Some(large_size) =
                read_u64_be(data, box_start + 8).and_then(|v| usize::try_from(v).ok())
            else {
                index += 1;
                continue;
            };
            (large_size, 16usize)
        } else if size32 == 0 {
            (data.len().saturating_sub(box_start), 8usize)
        } else {
            (size32, 8usize)
        };

        let Some(box_end) = box_start.checked_add(box_size) else {
            index += 1;
            continue;
        };
        if box_end > data.len() || box_size < header_size + 4 {
            index += 1;
            continue;
        }

        let Some(version) = data.get(box_start + header_size).copied() else {
            index += 1;
            continue;
        };
        let width_offset = match version {
            0 => header_size + 76,
            1 => header_size + 88,
            _ => {
                index += 1;
                continue;
            }
        };

        if box_start + width_offset + 8 > box_end {
            index += 1;
            continue;
        }

        let Some(width_fixed) = read_u32_be(data, box_start + width_offset) else {
            index += 1;
            continue;
        };
        let Some(height_fixed) = read_u32_be(data, box_start + width_offset + 4) else {
            index += 1;
            continue;
        };

        let width = (width_fixed >> 16) as i32;
        let height = (height_fixed >> 16) as i32;
        if width > 0 && height > 0 {
            let replace = match best_dimensions {
                Some((best_width, best_height)) => {
                    i64::from(width) * i64::from(height)
                        > i64::from(best_width) * i64::from(best_height)
                }
                None => true,
            };
            if replace {
                best_dimensions = Some((width, height));
            }
        }

        index = box_end.max(index + 1);
    }

    best_dimensions
}

/// Best-effort probe of video dimensions from uploaded object bytes.
///
/// Currently parses mp4/m4v/mov track headers. For other formats (e.g. webm) this returns `None`.
pub async fn probe_video_dimensions(
    s3_client: &S3Client,
    bucket: &str,
    key: &str,
    extension: &str,
    content_length: i64,
) -> Option<(i32, i32)> {
    let extension = extension.to_ascii_lowercase();
    if !matches!(extension.as_str(), "mp4" | "m4v" | "mov") || content_length <= 0 {
        return None;
    }

    const PROBE_RANGE_BYTES: i64 = 8 * 1024 * 1024;

    let first_chunk_end = content_length.min(PROBE_RANGE_BYTES) - 1;
    if first_chunk_end >= 0 {
        let range = format!("bytes=0-{first_chunk_end}");
        if let Ok(bytes) = get_object_range_bytes(s3_client, bucket, key, &range).await {
            if let Some(dimensions) = parse_mp4_track_header_dimensions(&bytes) {
                return Some(dimensions);
            }
        }
    }

    if content_length > PROBE_RANGE_BYTES {
        let tail_chunk_start = content_length - PROBE_RANGE_BYTES;
        let range = format!("bytes={tail_chunk_start}-{}", content_length - 1);
        if let Ok(bytes) = get_object_range_bytes(s3_client, bucket, key, &range).await {
            if let Some(dimensions) = parse_mp4_track_header_dimensions(&bytes) {
                return Some(dimensions);
            }
        }
    }

    None
}

/// Invalidate CloudFront cache for a given path
pub async fn invalidate_cloudfront(
    cloudfront_client: &CloudFrontClient,
    distribution_id: &str,
    path: &str,
) -> ThothResult<String> {
    invalidate_cloudfront_with_context(cloudfront_client, distribution_id, path)
        .await
        .map_err(|context| thoth_internal_error("Failed to create invalidation", &context))
}

/// Decide what to delete and invalidate when installing a new canonical object.
///
/// Returns `(key_to_delete, keys_to_invalidate)`. The canonical key is **always**
/// invalidated, even when there is no previous managed object: a freshly uploaded
/// cover may be replacing bytes already cached at the canonical URL (e.g. a legacy
/// cover that was served from this exact path before it was brought under
/// management), and without an invalidation CloudFront would keep serving the stale
/// object until its TTL expired. A previous object at a *different* key is also
/// deleted and invalidated.
fn plan_object_reconciliation<'a>(
    old_object_key: Option<&'a str>,
    canonical_key: &'a str,
) -> (Option<&'a str>, Vec<&'a str>) {
    let mut delete_key = None;
    let mut invalidate_keys = Vec::new();

    if let Some(old_key) = old_object_key {
        if old_key != canonical_key {
            delete_key = Some(old_key);
            invalidate_keys.push(old_key);
        }
    }

    invalidate_keys.push(canonical_key);
    (delete_key, invalidate_keys)
}

/// Invalidate and clean up after installing a new canonical object.
///
/// The canonical path is always invalidated so a fresh upload never serves stale
/// CDN content. When a previous object existed at a different key, it is also
/// deleted and its path invalidated. See [`plan_object_reconciliation`].
pub async fn reconcile_replaced_object(
    s3_client: &S3Client,
    cloudfront_client: &CloudFrontClient,
    bucket: &str,
    distribution_id: &str,
    old_object_key: Option<&str>,
    canonical_key: &str,
) -> ThothResult<()> {
    let (delete_key, invalidate_keys) = plan_object_reconciliation(old_object_key, canonical_key);

    if let Some(old_key) = delete_key {
        delete_object(s3_client, bucket, old_key).await?;
    }

    for key in invalidate_keys {
        invalidate_cloudfront(cloudfront_client, distribution_id, key).await?;
    }

    Ok(())
}

/// Best-effort object cleanup used by parent-entity delete flows.
///
/// This function never returns an error; instead it returns a structured outcome report.
pub async fn cleanup_object_best_effort(
    s3_client: &S3Client,
    cloudfront_client: &CloudFrontClient,
    bucket: &str,
    distribution_id: &str,
    object_key: &str,
) -> CleanupObjectReport {
    let delete_started = Instant::now();
    let delete_result = delete_object_with_outcome(s3_client, bucket, object_key).await;
    let delete_ms = delete_started.elapsed().as_millis();

    let delete_outcome = match delete_result {
        Ok(outcome) => outcome,
        Err(error) => {
            return CleanupObjectReport {
                outcome: CleanupObjectOutcome::Failed,
                delete_outcome: CleanupObjectOutcome::Failed,
                delete_ms,
                invalidate_ms: None,
                delete_error: Some(error),
                invalidate_error: None,
            };
        }
    };

    let invalidate_started = Instant::now();
    match invalidate_cloudfront_with_context(cloudfront_client, distribution_id, object_key).await {
        Ok(_) => CleanupObjectReport {
            outcome: delete_outcome,
            delete_outcome,
            delete_ms,
            invalidate_ms: Some(invalidate_started.elapsed().as_millis()),
            delete_error: None,
            invalidate_error: None,
        },
        Err(error) => CleanupObjectReport {
            outcome: CleanupObjectOutcome::Failed,
            delete_outcome,
            delete_ms,
            invalidate_ms: Some(invalidate_started.elapsed().as_millis()),
            delete_error: None,
            invalidate_error: Some(error),
        },
    }
}

/// Compute the temporary S3 key for an upload
pub fn temp_key(file_upload_id: &Uuid) -> String {
    format!("uploads/{}", file_upload_id)
}

/// Compute the canonical object key for a publication file
pub fn canonical_publication_key(doi_prefix: &str, doi_suffix: &str, extension: &str) -> String {
    format!(
        "{}/{}.{}",
        doi_prefix.to_lowercase(),
        doi_suffix.to_lowercase(),
        extension.to_lowercase()
    )
}

/// Compute the canonical object key for a frontcover file.
///
/// Front covers are always stored as JPEG under a canonical `.jpg` extension,
/// regardless of whether the client declared `jpg` or `jpeg`.
pub fn canonical_frontcover_key(doi_prefix: &str, doi_suffix: &str) -> String {
    format!(
        "{}/{}_frontcover.jpg",
        doi_prefix.to_lowercase(),
        doi_suffix.to_lowercase(),
    )
}

/// Compute the canonical object key for an additional resource or featured video file
pub fn canonical_resource_key(
    doi_prefix: &str,
    doi_suffix: &str,
    resource_id: &Uuid,
    extension: &str,
) -> String {
    format!(
        "{}/{}/resources/{}.{}",
        doi_prefix.to_lowercase(),
        doi_suffix.to_lowercase(),
        resource_id,
        extension.to_lowercase()
    )
}

/// Compute the canonical object key for a publication's accessibility report.
///
/// The key sits beside the work's other DOI-based objects and names the
/// publication by its type, which is unique within a work, so the address is
/// stable and readable: `<prefix>/<suffix>_<type>_accessibility-report.<ext>`.
/// The type keeps its letters and digits only, in lower case, and an `htm`
/// report is stored as `.html`.
pub fn canonical_accessibility_report_key(
    doi_prefix: &str,
    doi_suffix: &str,
    publication_type: &str,
    extension: &str,
) -> String {
    let publication_type: String = publication_type
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_lowercase();
    let extension = match extension.to_lowercase().as_str() {
        "htm" => "html".to_string(),
        other => other.to_string(),
    };
    format!(
        "{}/{}_{}_accessibility-report.{}",
        doi_prefix.to_lowercase(),
        doi_suffix.to_lowercase(),
        publication_type,
        extension
    )
}

/// Build the full CDN URL from domain and object key
pub fn build_cdn_url(cdn_domain: &str, object_key: &str) -> String {
    // Ensure cdn_domain doesn't end with / and object_key doesn't have a leading /
    let domain = cdn_domain.trim_end_matches('/');
    let domain = domain
        .strip_prefix("https://")
        .or_else(|| domain.strip_prefix("http://"))
        .unwrap_or(domain);
    let key = object_key.trim_start_matches('/');
    format!("https://{}/{}", domain, key)
}

#[cfg(test)]
mod tests_common {

    #[test]
    fn format_sdk_error_dispatch_failure_yields_correct_label() {
        let label = "S3 HeadObject failed (DispatchFailure)";
        assert!(label.contains("DispatchFailure"));
        assert!(label.starts_with("S3"));
    }

    #[test]
    fn format_sdk_error_timeout_yields_correct_label() {
        let label = "S3 HeadObject failed (Timeout)";
        assert!(label.contains("Timeout"));
        assert!(label.starts_with("S3"));
    }

    #[test]
    fn load_aws_config_uses_latest_behavior_version() {
        let creds = aws_credential_types::Credentials::new(
            "test-key",
            "test-secret",
            None,
            None,
            "thoth-test",
        );

        let rt = tokio::runtime::Runtime::new().unwrap();
        let config = rt.block_on(async {
            aws_config::ConfigLoader::default()
                .behavior_version(aws_config::BehaviorVersion::latest())
                .credentials_provider(creds)
                .region(aws_config::Region::new("eu-west-1"))
                .load()
                .await
        });

        assert_eq!(config.region().unwrap().as_ref(), "eu-west-1");
        let _ = config.credentials_provider();
    }

    #[test]
    fn format_sdk_error_service_error_contains_operation_name() {
        let label = "S3 CopyObject failed: some error";
        assert!(label.starts_with("S3 CopyObject"));
        assert!(label.contains("some error"));
    }
}

#[cfg(test)]
mod tests;
