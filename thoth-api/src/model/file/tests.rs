use super::*;
use crate::model::Uuid;

const TEST_SHA256_HEX: &str = "444b138b41e3c48ca505b1740091b0c93ce9a71c7c9d24956e6cf8716f1aad7e";

#[cfg(feature = "backend")]
fn make_new_frontcover_file(work_id: Uuid, object_key: impl Into<String>) -> NewFile {
    let object_key = object_key.into();
    NewFile {
        file_type: FileType::Frontcover,
        work_id: Some(work_id),
        publication_id: None,
        additional_resource_id: None,
        work_featured_video_id: None,
        object_key: object_key.clone(),
        cdn_url: format!("https://cdn.example.org/{object_key}"),
        mime_type: "image/jpeg".to_string(),
        bytes: 1024,
        sha256: TEST_SHA256_HEX.to_string(),
    }
}

#[cfg(feature = "backend")]
fn make_new_publication_file(publication_id: Uuid, object_key: impl Into<String>) -> NewFile {
    let object_key = object_key.into();
    NewFile {
        file_type: FileType::Publication,
        work_id: None,
        publication_id: Some(publication_id),
        additional_resource_id: None,
        work_featured_video_id: None,
        object_key: object_key.clone(),
        cdn_url: format!("https://cdn.example.org/{object_key}"),
        mime_type: "application/pdf".to_string(),
        bytes: 2048,
        sha256: TEST_SHA256_HEX.to_string(),
    }
}

#[cfg(feature = "backend")]
fn make_new_frontcover_upload(work_id: Uuid, extension: impl Into<String>) -> NewFileUpload {
    NewFileUpload {
        file_type: FileType::Frontcover,
        work_id: Some(work_id),
        publication_id: None,
        additional_resource_id: None,
        work_featured_video_id: None,
        declared_mime_type: "image/jpeg".to_string(),
        declared_extension: extension.into(),
        declared_sha256: TEST_SHA256_HEX.to_string(),
    }
}

#[cfg(feature = "backend")]
fn make_new_publication_upload(
    publication_id: Uuid,
    extension: impl Into<String>,
) -> NewFileUpload {
    NewFileUpload {
        file_type: FileType::Publication,
        work_id: None,
        publication_id: Some(publication_id),
        additional_resource_id: None,
        work_featured_video_id: None,
        declared_mime_type: "application/pdf".to_string(),
        declared_extension: extension.into(),
        declared_sha256: TEST_SHA256_HEX.to_string(),
    }
}

#[cfg(feature = "backend")]
fn make_new_accessibility_report_upload(
    publication_id: Uuid,
    extension: impl Into<String>,
    mime_type: impl Into<String>,
) -> NewFileUpload {
    NewFileUpload {
        file_type: FileType::AccessibilityReport,
        work_id: None,
        publication_id: Some(publication_id),
        additional_resource_id: None,
        work_featured_video_id: None,
        declared_mime_type: mime_type.into(),
        declared_extension: extension.into(),
        declared_sha256: TEST_SHA256_HEX.to_string(),
    }
}

#[cfg(feature = "backend")]
fn make_new_accessibility_report_file(
    publication_id: Uuid,
    object_key: impl Into<String>,
) -> NewFile {
    let object_key = object_key.into();
    NewFile {
        file_type: FileType::AccessibilityReport,
        work_id: None,
        publication_id: Some(publication_id),
        additional_resource_id: None,
        work_featured_video_id: None,
        object_key: object_key.clone(),
        cdn_url: format!("https://cdn.example.org/{object_key}"),
        mime_type: "text/html".to_string(),
        bytes: 512,
        sha256: TEST_SHA256_HEX.to_string(),
    }
}

#[cfg(feature = "backend")]
fn make_new_additional_resource_upload(
    additional_resource_id: Uuid,
    extension: impl Into<String>,
) -> NewFileUpload {
    NewFileUpload {
        file_type: FileType::AdditionalResource,
        work_id: None,
        publication_id: None,
        additional_resource_id: Some(additional_resource_id),
        work_featured_video_id: None,
        declared_mime_type: "application/json".to_string(),
        declared_extension: extension.into(),
        declared_sha256: TEST_SHA256_HEX.to_string(),
    }
}

#[cfg(feature = "backend")]
fn make_new_work_featured_video_upload(
    work_featured_video_id: Uuid,
    extension: impl Into<String>,
) -> NewFileUpload {
    NewFileUpload {
        file_type: FileType::WorkFeaturedVideo,
        work_id: None,
        publication_id: None,
        additional_resource_id: None,
        work_featured_video_id: Some(work_featured_video_id),
        declared_mime_type: "video/mp4".to_string(),
        declared_extension: extension.into(),
        declared_sha256: TEST_SHA256_HEX.to_string(),
    }
}

#[cfg(feature = "backend")]
fn create_pdf_publication(
    pool: &crate::db::PgPool,
    work_id: Uuid,
) -> crate::model::publication::Publication {
    use crate::model::publication::{NewPublication, Publication, PublicationType};
    use crate::model::Crud;

    let new_publication = NewPublication {
        publication_type: PublicationType::Pdf,
        work_id,
        isbn: None,
        width_mm: None,
        width_in: None,
        height_mm: None,
        height_in: None,
        depth_mm: None,
        depth_in: None,
        weight_g: None,
        weight_oz: None,
        accessibility_standard: None,
        accessibility_additional_standard: None,
        accessibility_exception: None,
        accessibility_report_url: None,
    };

    Publication::create(pool, &new_publication).expect("Failed to create PDF publication")
}

#[cfg(feature = "backend")]
fn create_work_featured_video(
    pool: &crate::db::PgPool,
    work_id: Uuid,
) -> crate::model::work_featured_video::WorkFeaturedVideo {
    use crate::model::work_featured_video::{NewWorkFeaturedVideo, WorkFeaturedVideo};
    use crate::model::Crud;

    let new_video = NewWorkFeaturedVideo {
        work_id,
        title: "Hosted video".to_string(),
        url: None,
        width: 560,
        height: 315,
    };

    WorkFeaturedVideo::create(pool, &new_video).expect("Failed to create featured video")
}

#[cfg(feature = "backend")]
fn create_additional_resource(
    pool: &crate::db::PgPool,
    work_id: Uuid,
) -> crate::model::additional_resource::AdditionalResource {
    use crate::model::additional_resource::{
        AdditionalResource, NewAdditionalResource, ResourceType,
    };
    use crate::model::Crud;

    let new_resource = NewAdditionalResource {
        work_id,
        title: "Dataset".to_string(),
        description: None,
        attribution: None,
        resource_type: ResourceType::Dataset,
        doi: None,
        handle: None,
        url: None,
        date: None,
        resource_ordinal: 1,
    };

    AdditionalResource::create(pool, &new_resource).expect("Failed to create additional resource")
}

#[cfg(feature = "backend")]
fn make_new_additional_resource_file(
    additional_resource_id: Uuid,
    object_key: impl Into<String>,
) -> NewFile {
    let object_key = object_key.into();
    NewFile {
        file_type: FileType::AdditionalResource,
        work_id: None,
        publication_id: None,
        additional_resource_id: Some(additional_resource_id),
        work_featured_video_id: None,
        object_key: object_key.clone(),
        cdn_url: format!("https://cdn.example.org/{object_key}"),
        mime_type: "application/json".to_string(),
        bytes: 4096,
        sha256: TEST_SHA256_HEX.to_string(),
    }
}

#[cfg(feature = "backend")]
fn make_new_work_featured_video_file(
    work_featured_video_id: Uuid,
    object_key: impl Into<String>,
) -> NewFile {
    let object_key = object_key.into();
    NewFile {
        file_type: FileType::WorkFeaturedVideo,
        work_id: None,
        publication_id: None,
        additional_resource_id: None,
        work_featured_video_id: Some(work_featured_video_id),
        object_key: object_key.clone(),
        cdn_url: format!("https://cdn.example.org/{object_key}"),
        mime_type: "video/mp4".to_string(),
        bytes: 8192,
        sha256: TEST_SHA256_HEX.to_string(),
    }
}

mod display_and_parse {
    use super::*;

    #[test]
    fn filetype_display_formats_expected_strings() {
        assert_eq!(format!("{}", FileType::Publication), "publication");
        assert_eq!(format!("{}", FileType::Frontcover), "frontcover");
        assert_eq!(
            format!("{}", FileType::AdditionalResource),
            "additional_resource"
        );
        assert_eq!(
            format!("{}", FileType::WorkFeaturedVideo),
            "work_featured_video"
        );
        assert_eq!(
            format!("{}", FileType::AccessibilityReport),
            "accessibility_report"
        );
    }

    #[test]
    fn filetype_fromstr_parses_expected_values() {
        use std::str::FromStr;

        assert_eq!(
            FileType::from_str("publication").unwrap(),
            FileType::Publication
        );
        assert_eq!(
            FileType::from_str("frontcover").unwrap(),
            FileType::Frontcover
        );
        assert_eq!(
            FileType::from_str("additional_resource").unwrap(),
            FileType::AdditionalResource
        );
        assert_eq!(
            FileType::from_str("work_featured_video").unwrap(),
            FileType::WorkFeaturedVideo
        );
        assert_eq!(
            FileType::from_str("accessibility_report").unwrap(),
            FileType::AccessibilityReport
        );
        assert!(FileType::from_str("Publication").is_err());
        assert!(FileType::from_str("cover").is_err());
    }
}

#[cfg(feature = "backend")]
mod conversions {
    use super::*;
    use crate::model::tests::db::setup_test_db;
    use crate::model::tests::{assert_db_enum_roundtrip, assert_graphql_enum_roundtrip};

    #[test]
    fn filetype_graphql_roundtrip() {
        assert_graphql_enum_roundtrip(FileType::Publication);
        assert_graphql_enum_roundtrip(FileType::Frontcover);
        assert_graphql_enum_roundtrip(FileType::AdditionalResource);
        assert_graphql_enum_roundtrip(FileType::WorkFeaturedVideo);
        assert_graphql_enum_roundtrip(FileType::AccessibilityReport);
    }

    #[test]
    fn filetype_db_enum_roundtrip() {
        let (_guard, pool) = setup_test_db();

        assert_db_enum_roundtrip::<FileType, crate::schema::sql_types::FileType>(
            pool.as_ref(),
            "'publication'::file_type",
            FileType::Publication,
        );
        assert_db_enum_roundtrip::<FileType, crate::schema::sql_types::FileType>(
            pool.as_ref(),
            "'frontcover'::file_type",
            FileType::Frontcover,
        );
        assert_db_enum_roundtrip::<FileType, crate::schema::sql_types::FileType>(
            pool.as_ref(),
            "'additional_resource'::file_type",
            FileType::AdditionalResource,
        );
        assert_db_enum_roundtrip::<FileType, crate::schema::sql_types::FileType>(
            pool.as_ref(),
            "'work_featured_video'::file_type",
            FileType::WorkFeaturedVideo,
        );
        assert_db_enum_roundtrip::<FileType, crate::schema::sql_types::FileType>(
            pool.as_ref(),
            "'accessibility_report'::file_type",
            FileType::AccessibilityReport,
        );
    }
}

mod helpers {
    use super::*;
    use crate::model::{Crud, Timestamp};

    #[test]
    fn pk_returns_file_id() {
        let file_id = Uuid::new_v4();
        let file = File {
            file_id,
            file_type: FileType::Frontcover,
            work_id: None,
            publication_id: None,
            additional_resource_id: None,
            work_featured_video_id: None,
            object_key: "test/key".to_string(),
            cdn_url: "https://cdn.example.com/test.jpg".to_string(),
            mime_type: "image/jpeg".to_string(),
            bytes: 1024,
            sha256: TEST_SHA256_HEX.to_string(),
            created_at: Timestamp::default(),
            updated_at: Timestamp::default(),
        };

        assert_eq!(file.pk(), file_id);
    }

    #[test]
    fn pk_returns_file_upload_id() {
        let file_upload_id = Uuid::new_v4();
        let upload = FileUpload {
            file_upload_id,
            file_type: FileType::Frontcover,
            work_id: None,
            publication_id: None,
            additional_resource_id: None,
            work_featured_video_id: None,
            declared_mime_type: "image/jpeg".to_string(),
            declared_extension: "jpg".to_string(),
            declared_sha256: TEST_SHA256_HEX.to_string(),
            created_at: Timestamp::default(),
            updated_at: Timestamp::default(),
        };

        assert_eq!(upload.pk(), file_upload_id);
    }
}

#[cfg(feature = "backend")]
mod validation {
    use super::*;
    use crate::model::additional_resource::ResourceType;
    use crate::model::publication::PublicationType;
    use thoth_errors::ThothError;

    #[test]
    fn frontcover_allows_only_jpeg_extensions() {
        for ext in ["jpg", "jpeg"] {
            assert!(FilePolicy::validate_file_extension(ext, &FileType::Frontcover, None).is_ok());
        }
    }

    #[test]
    fn frontcover_extension_validation_is_case_insensitive() {
        assert!(FilePolicy::validate_file_extension("JPG", &FileType::Frontcover, None).is_ok());
        assert!(FilePolicy::validate_file_extension("JPEG", &FileType::Frontcover, None).is_ok());
        assert!(FilePolicy::validate_file_extension("JpEg", &FileType::Frontcover, None).is_ok());
    }

    #[test]
    fn frontcover_rejects_non_jpeg_extensions() {
        for ext in ["png", "webp", "gif", "tiff", "svg", "pdf"] {
            assert_eq!(
                FilePolicy::validate_file_extension(ext, &FileType::Frontcover, None).unwrap_err(),
                ThothError::InvalidFileExtension,
                "extension {ext:?} should be rejected for front covers"
            );
        }
    }

    #[test]
    fn publication_pdf_allows_pdf() {
        assert!(FilePolicy::validate_file_extension(
            "pdf",
            &FileType::Publication,
            Some(PublicationType::Pdf)
        )
        .is_ok());
    }

    #[test]
    fn publication_pdf_rejects_other_extensions() {
        assert_eq!(
            FilePolicy::validate_file_extension(
                "epub",
                &FileType::Publication,
                Some(PublicationType::Pdf)
            )
            .unwrap_err(),
            ThothError::InvalidFileExtension
        );
    }

    #[test]
    fn publication_requires_publication_type_for_validation() {
        assert_eq!(
            FilePolicy::validate_file_extension("pdf", &FileType::Publication, None).unwrap_err(),
            ThothError::PublicationTypeRequiredForFileValidation
        );
    }

    #[test]
    fn publication_rejects_unsupported_publication_types() {
        assert_eq!(
            FilePolicy::validate_file_extension(
                "pdf",
                &FileType::Publication,
                Some(PublicationType::Paperback)
            )
            .unwrap_err(),
            ThothError::UnsupportedPublicationTypeForFileUpload
        );
    }

    #[test]
    fn frontcover_accepts_only_image_jpeg_mime() {
        for ext in ["jpg", "jpeg"] {
            assert!(FilePolicy::validate_file_mime_type(
                ext,
                &FileType::Frontcover,
                None,
                "image/jpeg"
            )
            .is_ok());
        }

        // MIME matching is case-insensitive and ignores optional parameters.
        assert!(FilePolicy::validate_file_mime_type(
            "jpg",
            &FileType::Frontcover,
            None,
            "IMAGE/JPEG"
        )
        .is_ok());
        assert!(FilePolicy::validate_file_mime_type(
            "jpeg",
            &FileType::Frontcover,
            None,
            "image/jpeg; charset=binary"
        )
        .is_ok());

        for mime in [
            "image/png",
            "image/webp",
            "image/jpg",
            "application/octet-stream",
            "text/plain",
        ] {
            assert_eq!(
                FilePolicy::validate_file_mime_type("jpg", &FileType::Frontcover, None, mime)
                    .unwrap_err(),
                ThothError::InvalidFileMimeType,
                "MIME type {mime:?} should be rejected for front covers"
            );
        }

        // Disallowed extensions fail extension validation even with a JPEG MIME type.
        for ext in ["png", "webp"] {
            assert_eq!(
                FilePolicy::validate_file_mime_type(ext, &FileType::Frontcover, None, "image/jpeg")
                    .unwrap_err(),
                ThothError::InvalidFileExtension,
                "extension {ext:?} should be rejected for front covers"
            );
        }
    }

    #[test]
    fn publication_mime_allows_accepted_aliases() {
        assert!(FilePolicy::validate_file_mime_type(
            "pdf",
            &FileType::Publication,
            Some(PublicationType::Pdf),
            "application/octet-stream"
        )
        .is_ok());

        assert!(FilePolicy::validate_file_mime_type(
            "xml",
            &FileType::Publication,
            Some(PublicationType::Xml),
            "text/xml"
        )
        .is_ok());

        assert!(FilePolicy::validate_file_mime_type(
            "mp3",
            &FileType::Publication,
            Some(PublicationType::Mp3),
            "audio/mp3"
        )
        .is_ok());

        assert!(FilePolicy::validate_file_mime_type(
            "zip",
            &FileType::Publication,
            Some(PublicationType::Xml),
            "application/zip"
        )
        .is_ok());
    }

    #[test]
    fn publication_mime_rejects_invalid_values() {
        assert_eq!(
            FilePolicy::validate_file_mime_type(
                "pdf",
                &FileType::Publication,
                Some(PublicationType::Pdf),
                "application/epub+zip"
            )
            .unwrap_err(),
            ThothError::InvalidFileMimeType
        );
    }

    #[test]
    fn publication_size_limits_are_enforced() {
        let fifty_kib = 50 * 1024;
        let five_gib = 5 * 1024 * 1024 * 1024;
        assert!(FilePolicy::validate_file_size(fifty_kib, &FileType::Publication).is_ok());
        assert!(FilePolicy::validate_file_size(five_gib, &FileType::Publication).is_ok());

        assert_eq!(
            FilePolicy::validate_file_size(fifty_kib - 1, &FileType::Publication).unwrap_err(),
            ThothError::FileTooSmall
        );
        assert_eq!(
            FilePolicy::validate_file_size(five_gib + 1, &FileType::Publication).unwrap_err(),
            ThothError::FileTooLarge
        );
    }

    #[test]
    fn frontcover_size_limits_are_enforced() {
        let fifty_kib = 50 * 1024;
        let fifty_mib = 50 * 1024 * 1024;
        assert!(FilePolicy::validate_file_size(fifty_kib, &FileType::Frontcover).is_ok());
        assert!(FilePolicy::validate_file_size(fifty_mib, &FileType::Frontcover).is_ok());

        assert_eq!(
            FilePolicy::validate_file_size(fifty_kib - 1, &FileType::Frontcover).unwrap_err(),
            ThothError::FileTooSmall
        );
        assert_eq!(
            FilePolicy::validate_file_size(fifty_mib + 1, &FileType::Frontcover).unwrap_err(),
            ThothError::FileTooLarge
        );
    }

    #[test]
    fn accessibility_report_allows_only_html_and_pdf_extensions() {
        // The publication type plays no part: a report may accompany any publication.
        for publication_type in [
            None,
            Some(PublicationType::Epub),
            Some(PublicationType::Pdf),
        ] {
            for extension in ["html", "htm", "pdf", "HTML", "Pdf"] {
                assert!(FilePolicy::validate_file_extension(
                    extension,
                    &FileType::AccessibilityReport,
                    publication_type
                )
                .is_ok());
            }
            for extension in ["docx", "txt", "xhtml", "epub", ""] {
                assert_eq!(
                    FilePolicy::validate_file_extension(
                        extension,
                        &FileType::AccessibilityReport,
                        publication_type
                    )
                    .unwrap_err(),
                    ThothError::InvalidFileExtension
                );
            }
        }
    }

    #[test]
    fn accessibility_report_mime_must_match_its_extension() {
        let accepted = [
            ("html", "text/html"),
            ("htm", "text/html"),
            ("HTML", "text/html; charset=utf-8"),
            ("pdf", "application/pdf"),
        ];
        for (extension, mime_type) in accepted {
            assert!(FilePolicy::validate_file_mime_type(
                extension,
                &FileType::AccessibilityReport,
                None,
                mime_type
            )
            .is_ok());
        }

        // A report must open in a browser, so the generic binary type is refused
        // (unlike publication files), as is the other format's type.
        let rejected = [
            ("html", "application/octet-stream"),
            ("pdf", "application/octet-stream"),
            ("html", "application/pdf"),
            ("pdf", "text/html"),
            ("html", "application/xhtml+xml"),
        ];
        for (extension, mime_type) in rejected {
            assert_eq!(
                FilePolicy::validate_file_mime_type(
                    extension,
                    &FileType::AccessibilityReport,
                    None,
                    mime_type
                )
                .unwrap_err(),
                ThothError::InvalidFileMimeType
            );
        }
        assert_eq!(
            FilePolicy::validate_file_mime_type(
                "docx",
                &FileType::AccessibilityReport,
                None,
                "text/html"
            )
            .unwrap_err(),
            ThothError::InvalidFileExtension
        );
    }

    #[test]
    fn accessibility_report_size_limits_are_enforced() {
        let twenty_mib = 20 * 1024 * 1024;
        assert!(FilePolicy::validate_file_size(1, &FileType::AccessibilityReport).is_ok());
        assert!(FilePolicy::validate_file_size(twenty_mib, &FileType::AccessibilityReport).is_ok());

        assert_eq!(
            FilePolicy::validate_file_size(0, &FileType::AccessibilityReport).unwrap_err(),
            ThothError::FileTooSmall
        );
        assert_eq!(
            FilePolicy::validate_file_size(twenty_mib + 1, &FileType::AccessibilityReport)
                .unwrap_err(),
            ThothError::FileTooLarge
        );
    }

    #[test]
    fn new_file_upload_from_accessibility_report_lowercases_extension() {
        let publication_id = Uuid::new_v4();
        let data = NewAccessibilityReportFileUpload {
            publication_id,
            declared_mime_type: "text/html".to_string(),
            declared_extension: "HTML".to_string(),
            declared_sha256: TEST_SHA256_HEX.to_string(),
        };

        let upload: NewFileUpload = data.into();
        assert_eq!(upload.file_type, FileType::AccessibilityReport);
        assert_eq!(upload.publication_id, Some(publication_id));
        assert!(upload.work_id.is_none());
        assert!(upload.additional_resource_id.is_none());
        assert!(upload.work_featured_video_id.is_none());
        assert_eq!(upload.declared_extension, "html");
    }

    #[test]
    fn new_file_upload_from_publication_lowercases_extension() {
        let data = NewPublicationFileUpload {
            publication_id: Uuid::new_v4(),
            declared_mime_type: "application/pdf".to_string(),
            declared_extension: "PDF".to_string(),
            declared_sha256: TEST_SHA256_HEX.to_string(),
        };

        let upload: NewFileUpload = data.into();
        assert_eq!(upload.file_type, FileType::Publication);
        assert_eq!(upload.declared_extension, "pdf");
    }

    #[test]
    fn new_file_upload_from_frontcover_lowercases_extension() {
        let data = NewFrontcoverFileUpload {
            work_id: Uuid::new_v4(),
            declared_mime_type: "image/jpeg".to_string(),
            declared_extension: "JPG".to_string(),
            declared_sha256: TEST_SHA256_HEX.to_string(),
        };

        let upload: NewFileUpload = data.into();
        assert_eq!(upload.file_type, FileType::Frontcover);
        assert_eq!(upload.declared_extension, "jpg");
    }

    #[test]
    fn new_file_upload_from_additional_resource_lowercases_extension() {
        let data = NewAdditionalResourceFileUpload {
            additional_resource_id: Uuid::new_v4(),
            declared_mime_type: "image/png".to_string(),
            declared_extension: "PNG".to_string(),
            declared_sha256: TEST_SHA256_HEX.to_string(),
        };

        let upload: NewFileUpload = data.into();
        assert_eq!(upload.file_type, FileType::AdditionalResource);
        assert_eq!(upload.declared_extension, "png");
    }

    #[test]
    fn additional_resource_image_formats_remain_unchanged() {
        // The JPEG-only restriction applies to front covers only: additional-resource
        // images must keep supporting their existing formats, including PNG and WebP.
        for ext in ["jpg", "jpeg", "png", "webp", "gif", "svg", "tif", "tiff"] {
            assert!(
                FilePolicy::validate_resource_file_extension(ext, ResourceType::Image).is_ok(),
                "extension {ext:?} should remain valid for additional-resource images"
            );
        }
        for mime in [
            "image/jpeg",
            "image/png",
            "image/webp",
            "image/gif",
            "image/svg+xml",
            "image/tiff",
            "application/octet-stream",
        ] {
            assert!(
                FilePolicy::validate_resource_file_mime_type(ResourceType::Image, mime).is_ok(),
                "MIME type {mime:?} should remain valid for additional-resource images"
            );
        }
    }

    #[test]
    fn resource_extension_and_mime_validation() {
        assert!(FilePolicy::validate_resource_file_extension("mp4", ResourceType::Video).is_ok());
        assert!(
            FilePolicy::validate_resource_file_mime_type(ResourceType::Video, "video/mp4").is_ok()
        );
        assert_eq!(
            FilePolicy::validate_resource_file_extension("exe", ResourceType::Video).unwrap_err(),
            ThothError::InvalidFileExtension
        );
        assert_eq!(
            FilePolicy::validate_resource_file_extension("mp4", ResourceType::Blog).unwrap_err(),
            ThothError::UnsupportedResourceTypeForFileUpload
        );
        assert_eq!(
            FilePolicy::validate_resource_file_mime_type(ResourceType::Video, "image/png")
                .unwrap_err(),
            ThothError::InvalidFileMimeType
        );
    }

    #[test]
    fn upload_request_headers_contains_required_checksum_headers() {
        let headers = upload_request_headers("application/pdf", TEST_SHA256_HEX)
            .expect("Expected upload headers");

        assert_eq!(headers.len(), 3);
        assert_eq!(headers[0].name, "Content-Type");
        assert_eq!(headers[0].value, "application/pdf");
        assert_eq!(headers[1].name, "x-amz-checksum-sha256");
        assert_eq!(
            headers[1].value,
            "REsTi0HjxIylBbF0AJGwyTzppxx8nSSVbmz4cW8arX4="
        );
        assert_eq!(headers[2].name, "x-amz-sdk-checksum-algorithm");
        assert_eq!(headers[2].value, "SHA256");
    }
}

#[cfg(feature = "backend")]
mod policy {
    use super::*;
    use crate::model::additional_resource::ResourceType;
    use crate::model::publication::PublicationType;
    use crate::model::tests::db::{
        create_imprint, create_publisher, create_work, setup_test_db, test_context_with_user,
        test_user_with_role,
    };
    use crate::model::Crud;
    use crate::policy::{CreatePolicy, DeletePolicy, Role};
    use thoth_errors::ThothError;

    #[test]
    fn crud_policy_allows_cdn_write_user_for_write() {
        let (_guard, pool) = setup_test_db();

        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);
        let publication = create_pdf_publication(pool.as_ref(), work.work_id);

        let org_id = publisher
            .zitadel_id
            .clone()
            .expect("publisher missing zitadel id");
        let user = test_user_with_role("file-user", Role::CdnWrite, &org_id);
        let ctx = test_context_with_user(pool.clone(), user);

        let new_file = make_new_frontcover_file(
            work.work_id,
            format!("10.1234/{}/cover.jpg", Uuid::new_v4()),
        );
        let new_upload = make_new_publication_upload(publication.publication_id, "pdf");

        let file = File::create(pool.as_ref(), &new_file).expect("Failed to create file");
        let upload =
            FileUpload::create(pool.as_ref(), &new_upload).expect("Failed to create file upload");

        assert!(FilePolicy::can_create(&ctx, &new_file, ()).is_ok());
        assert!(FilePolicy::can_create(&ctx, &new_upload, Some(PublicationType::Pdf)).is_ok());
        assert!(FilePolicy::can_delete(&ctx, &file).is_ok());
        assert!(FilePolicy::can_delete(&ctx, &upload).is_ok());
        assert!(FilePolicy::can_complete_upload(
            &ctx,
            &upload,
            Some(PublicationType::Pdf),
            None,
            60 * 1024,
            "application/pdf"
        )
        .is_ok());
    }

    #[test]
    fn crud_policy_rejects_user_without_cdn_write_role() {
        let (_guard, pool) = setup_test_db();

        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);
        let publication = create_pdf_publication(pool.as_ref(), work.work_id);

        let new_file = make_new_frontcover_file(
            work.work_id,
            format!("10.1234/{}/cover.jpg", Uuid::new_v4()),
        );
        let new_upload = make_new_publication_upload(publication.publication_id, "pdf");

        let file = File::create(pool.as_ref(), &new_file).expect("Failed to create file");
        let upload =
            FileUpload::create(pool.as_ref(), &new_upload).expect("Failed to create file upload");

        let user = test_user_with_role("file-user", Role::CdnWrite, "org-other");
        let ctx = test_context_with_user(pool.clone(), user);

        assert!(FilePolicy::can_create(&ctx, &new_file, ()).is_err());
        assert!(FilePolicy::can_create(&ctx, &new_upload, Some(PublicationType::Pdf)).is_err());
        assert!(FilePolicy::can_delete(&ctx, &file).is_err());
        assert!(FilePolicy::can_delete(&ctx, &upload).is_err());
        assert!(FilePolicy::can_complete_upload(
            &ctx,
            &upload,
            Some(PublicationType::Pdf),
            None,
            60 * 1024,
            "application/pdf"
        )
        .is_err());
    }

    #[test]
    fn can_complete_upload_validates_extension_and_publication_type() {
        let (_guard, pool) = setup_test_db();

        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);
        let publication = create_pdf_publication(pool.as_ref(), work.work_id);

        let org_id = publisher
            .zitadel_id
            .clone()
            .expect("publisher missing zitadel id");
        let user = test_user_with_role("file-user", Role::CdnWrite, &org_id);
        let ctx = test_context_with_user(pool.clone(), user);

        let valid_upload = FileUpload::create(
            pool.as_ref(),
            &make_new_publication_upload(publication.publication_id, "pdf"),
        )
        .expect("Failed to create valid upload");

        assert!(FilePolicy::can_complete_upload(
            &ctx,
            &valid_upload,
            Some(PublicationType::Pdf),
            None,
            60 * 1024,
            "application/pdf"
        )
        .is_ok());

        let other_work = create_work(pool.as_ref(), &imprint);
        let other_publication = create_pdf_publication(pool.as_ref(), other_work.work_id);

        let invalid_upload = FileUpload::create(
            pool.as_ref(),
            &make_new_publication_upload(other_publication.publication_id, "epub"),
        )
        .expect("Failed to create invalid upload");

        assert_eq!(
            FilePolicy::can_complete_upload(
                &ctx,
                &invalid_upload,
                Some(PublicationType::Pdf),
                None,
                60 * 1024,
                "application/pdf"
            )
            .unwrap_err(),
            ThothError::InvalidFileExtension
        );
        assert_eq!(
            FilePolicy::can_complete_upload(
                &ctx,
                &valid_upload,
                None,
                None,
                60 * 1024,
                "application/pdf"
            )
            .unwrap_err(),
            ThothError::PublicationTypeRequiredForFileValidation
        );
    }

    #[test]
    fn accessibility_report_upload_is_limited_to_the_publishers_cdn_writers() {
        use crate::model::tests::db::{test_context_anonymous, test_superuser};

        let (_guard, pool) = setup_test_db();

        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);
        let publication = create_pdf_publication(pool.as_ref(), work.work_id);
        let org_id = publisher
            .zitadel_id
            .clone()
            .expect("publisher missing zitadel id");

        let new_upload =
            make_new_accessibility_report_upload(publication.publication_id, "html", "text/html");
        let upload =
            FileUpload::create(pool.as_ref(), &new_upload).expect("Failed to create upload");
        let file = File::create(
            pool.as_ref(),
            &make_new_accessibility_report_file(
                publication.publication_id,
                format!("10.1234/{}_pdf_accessibility-report.html", Uuid::new_v4()),
            ),
        )
        .expect("Failed to create report file");

        let allowed = [
            test_user_with_role("cdn-user", Role::CdnWrite, &org_id),
            test_superuser("super-user"),
        ];
        for user in allowed {
            let ctx = test_context_with_user(pool.clone(), user);
            assert!(FilePolicy::can_create(&ctx, &new_upload, Some(PublicationType::Pdf)).is_ok());
            assert!(FilePolicy::can_complete_upload(
                &ctx,
                &upload,
                Some(PublicationType::Pdf),
                None,
                1,
                "text/html"
            )
            .is_ok());
            assert!(FilePolicy::can_delete(&ctx, &file).is_ok());
        }

        let refused = [
            // Signed in for the right publisher, but without the hosting role.
            Some(test_user_with_role(
                "publisher-user",
                Role::PublisherUser,
                &org_id,
            )),
            // The hosting role, but for another publisher.
            Some(test_user_with_role(
                "other-cdn-user",
                Role::CdnWrite,
                "org-other",
            )),
            None,
        ];
        for user in refused {
            let ctx = match user {
                Some(user) => test_context_with_user(pool.clone(), user),
                None => test_context_anonymous(pool.clone()),
            };
            assert!(FilePolicy::can_create(&ctx, &new_upload, Some(PublicationType::Pdf)).is_err());
            assert!(FilePolicy::can_complete_upload(
                &ctx,
                &upload,
                Some(PublicationType::Pdf),
                None,
                1,
                "text/html"
            )
            .is_err());
            assert!(FilePolicy::can_delete(&ctx, &file).is_err());
        }
    }

    #[test]
    fn can_complete_upload_validates_accessibility_reports() {
        let (_guard, pool) = setup_test_db();

        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);
        let publication = create_pdf_publication(pool.as_ref(), work.work_id);
        let org_id = publisher
            .zitadel_id
            .clone()
            .expect("publisher missing zitadel id");
        let user = test_user_with_role("file-user", Role::CdnWrite, &org_id);
        let ctx = test_context_with_user(pool.clone(), user);

        let upload = FileUpload::create(
            pool.as_ref(),
            &make_new_accessibility_report_upload(
                publication.publication_id,
                "pdf",
                "application/pdf",
            ),
        )
        .expect("Failed to create upload");

        // No publication type is needed, and a small file is fine.
        assert!(
            FilePolicy::can_complete_upload(&ctx, &upload, None, None, 1, "application/pdf")
                .is_ok()
        );
        // The stored object's own type is what counts, not the declared one.
        assert_eq!(
            FilePolicy::can_complete_upload(&ctx, &upload, None, None, 1, "text/html").unwrap_err(),
            ThothError::InvalidFileMimeType
        );
        assert_eq!(
            FilePolicy::can_complete_upload(&ctx, &upload, None, None, 0, "application/pdf")
                .unwrap_err(),
            ThothError::FileTooSmall
        );
        assert_eq!(
            FilePolicy::can_complete_upload(
                &ctx,
                &upload,
                None,
                None,
                20 * 1024 * 1024 + 1,
                "application/pdf"
            )
            .unwrap_err(),
            ThothError::FileTooLarge
        );
    }

    #[test]
    fn can_complete_upload_validates_resources_with_single_gate() {
        let (_guard, pool) = setup_test_db();

        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);
        let featured_video = create_work_featured_video(pool.as_ref(), work.work_id);

        let org_id = publisher
            .zitadel_id
            .clone()
            .expect("publisher missing zitadel id");
        let user = test_user_with_role("file-user", Role::CdnWrite, &org_id);
        let ctx = test_context_with_user(pool.clone(), user);

        let upload = FileUpload::create(
            pool.as_ref(),
            &NewFileUpload {
                file_type: FileType::WorkFeaturedVideo,
                work_id: None,
                publication_id: None,
                additional_resource_id: None,
                work_featured_video_id: Some(featured_video.work_featured_video_id),
                declared_mime_type: "video/mp4".to_string(),
                declared_extension: "mp4".to_string(),
                declared_sha256: TEST_SHA256_HEX.to_string(),
            },
        )
        .expect("Failed to create featured-video upload");

        assert!(FilePolicy::can_complete_upload(
            &ctx,
            &upload,
            None,
            Some(ResourceType::Video),
            1024,
            "video/mp4"
        )
        .is_ok());

        assert_eq!(
            FilePolicy::can_complete_upload(&ctx, &upload, None, None, 1024, "video/mp4")
                .unwrap_err(),
            ThothError::UnsupportedResourceTypeForFileUpload
        );
    }
}

#[cfg(feature = "backend")]
mod crud {
    use super::*;
    use crate::model::publication::Publication;
    use crate::model::tests::db::{
        create_imprint, create_publisher, create_work, setup_test_db, test_context,
        test_context_with_user, test_user_with_role,
    };
    use crate::model::work::Work;
    use crate::model::{Crud, Doi, PublisherId};
    use crate::policy::Role;
    use crate::storage::temp_key;
    use std::str::FromStr;
    use thoth_errors::ThothError;

    #[test]
    fn crud_roundtrip_file_create_fetch_delete() {
        let (_guard, pool) = setup_test_db();

        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);

        let new_file = make_new_frontcover_file(
            work.work_id,
            format!("10.1234/{}/cover.jpg", Uuid::new_v4()),
        );

        let file = File::create(pool.as_ref(), &new_file).expect("Failed to create file");
        let fetched = File::from_id(pool.as_ref(), &file.file_id).expect("Failed to fetch file");
        assert_eq!(fetched.file_id, file.file_id);

        let deleted = fetched
            .delete(pool.as_ref())
            .expect("Failed to delete file");
        assert!(File::from_id(pool.as_ref(), &deleted.file_id).is_err());
    }

    #[test]
    fn crud_roundtrip_file_upload_create_fetch_delete() {
        let (_guard, pool) = setup_test_db();

        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);

        let new_upload = make_new_frontcover_upload(work.work_id, "jpg");

        let upload =
            FileUpload::create(pool.as_ref(), &new_upload).expect("Failed to create file upload");
        let fetched = FileUpload::from_id(pool.as_ref(), &upload.file_upload_id)
            .expect("Failed to fetch file upload");
        assert_eq!(fetched.file_upload_id, upload.file_upload_id);

        let deleted = fetched
            .delete(pool.as_ref())
            .expect("Failed to delete file upload");
        assert!(FileUpload::from_id(pool.as_ref(), &deleted.file_upload_id).is_err());
    }

    #[test]
    fn delete_publication_cascades_associated_file_and_upload_rows() {
        let (_guard, pool) = setup_test_db();

        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);
        let publication = create_pdf_publication(pool.as_ref(), work.work_id);
        let publication_id = publication.publication_id;

        let file = File::create(
            pool.as_ref(),
            &make_new_publication_file(
                publication.publication_id,
                format!("10.1234/{}/publication.pdf", Uuid::new_v4()),
            ),
        )
        .expect("Failed to create publication file");
        let upload = FileUpload::create(
            pool.as_ref(),
            &make_new_publication_upload(publication.publication_id, "pdf"),
        )
        .expect("Failed to create publication file upload");

        publication
            .delete(pool.as_ref())
            .expect("Failed to delete publication");

        assert!(Publication::from_id(pool.as_ref(), &publication_id).is_err());
        assert!(File::from_id(pool.as_ref(), &file.file_id).is_err());
        assert!(FileUpload::from_id(pool.as_ref(), &upload.file_upload_id).is_err());
    }

    #[test]
    fn delete_work_cascades_all_associated_file_and_upload_rows() {
        let (_guard, pool) = setup_test_db();

        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);
        let work_id = work.work_id;
        let publication = create_pdf_publication(pool.as_ref(), work.work_id);
        let additional_resource = create_additional_resource(pool.as_ref(), work.work_id);
        let featured_video = create_work_featured_video(pool.as_ref(), work.work_id);

        let cover_file = File::create(
            pool.as_ref(),
            &make_new_frontcover_file(
                work.work_id,
                format!("10.1234/{}/cover.jpg", Uuid::new_v4()),
            ),
        )
        .expect("Failed to create frontcover file");
        let publication_file = File::create(
            pool.as_ref(),
            &make_new_publication_file(
                publication.publication_id,
                format!("10.1234/{}/publication.pdf", Uuid::new_v4()),
            ),
        )
        .expect("Failed to create publication file");
        let resource_file = File::create(
            pool.as_ref(),
            &make_new_additional_resource_file(
                additional_resource.additional_resource_id,
                format!("10.1234/{}/resources/data.json", Uuid::new_v4()),
            ),
        )
        .expect("Failed to create additional-resource file");
        let featured_file = File::create(
            pool.as_ref(),
            &make_new_work_featured_video_file(
                featured_video.work_featured_video_id,
                format!("10.1234/{}/resources/featured.mp4", Uuid::new_v4()),
            ),
        )
        .expect("Failed to create featured-video file");

        let cover_upload = FileUpload::create(
            pool.as_ref(),
            &make_new_frontcover_upload(work.work_id, "jpg"),
        )
        .expect("Failed to create frontcover upload");
        let publication_upload = FileUpload::create(
            pool.as_ref(),
            &make_new_publication_upload(publication.publication_id, "pdf"),
        )
        .expect("Failed to create publication upload");
        let resource_upload = FileUpload::create(
            pool.as_ref(),
            &make_new_additional_resource_upload(
                additional_resource.additional_resource_id,
                "json",
            ),
        )
        .expect("Failed to create additional-resource upload");
        let featured_upload = FileUpload::create(
            pool.as_ref(),
            &make_new_work_featured_video_upload(featured_video.work_featured_video_id, "mp4"),
        )
        .expect("Failed to create featured-video upload");

        work.delete(pool.as_ref()).expect("Failed to delete work");

        assert!(Work::from_id(pool.as_ref(), &work_id).is_err());
        assert!(File::from_id(pool.as_ref(), &cover_file.file_id).is_err());
        assert!(File::from_id(pool.as_ref(), &publication_file.file_id).is_err());
        assert!(File::from_id(pool.as_ref(), &resource_file.file_id).is_err());
        assert!(File::from_id(pool.as_ref(), &featured_file.file_id).is_err());
        assert!(FileUpload::from_id(pool.as_ref(), &cover_upload.file_upload_id).is_err());
        assert!(FileUpload::from_id(pool.as_ref(), &publication_upload.file_upload_id).is_err());
        assert!(FileUpload::from_id(pool.as_ref(), &resource_upload.file_upload_id).is_err());
        assert!(FileUpload::from_id(pool.as_ref(), &featured_upload.file_upload_id).is_err());
    }

    #[test]
    fn crud_lookup_helpers_return_expected_records() {
        let (_guard, pool) = setup_test_db();

        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);
        let publication = create_pdf_publication(pool.as_ref(), work.work_id);

        let frontcover_file = File::create(
            pool.as_ref(),
            &make_new_frontcover_file(
                work.work_id,
                format!("10.1234/{}/frontcover.jpg", Uuid::new_v4()),
            ),
        )
        .expect("Failed to create frontcover file");
        let publication_file = File::create(
            pool.as_ref(),
            &make_new_publication_file(
                publication.publication_id,
                format!("10.1234/{}/publication.pdf", Uuid::new_v4()),
            ),
        )
        .expect("Failed to create publication file");

        let from_object = File::from_object_key(pool.as_ref(), &frontcover_file.object_key)
            .expect("Failed to fetch by object key");
        assert_eq!(from_object.file_id, frontcover_file.file_id);

        let from_work = File::from_work_id(pool.as_ref(), &work.work_id)
            .expect("Failed to fetch frontcover by work id")
            .expect("Expected frontcover file");
        assert_eq!(from_work.file_id, frontcover_file.file_id);

        let from_publication =
            File::from_publication_id(pool.as_ref(), &publication.publication_id)
                .expect("Failed to fetch publication file by publication id")
                .expect("Expected publication file");
        assert_eq!(from_publication.file_id, publication_file.file_id);

        let other_work = create_work(pool.as_ref(), &imprint);
        let other_publication = create_pdf_publication(pool.as_ref(), other_work.work_id);
        assert!(File::from_work_id(pool.as_ref(), &other_work.work_id)
            .expect("Failed to query frontcover by work id")
            .is_none());
        assert!(
            File::from_publication_id(pool.as_ref(), &other_publication.publication_id)
                .expect("Failed to query publication file by publication id")
                .is_none()
        );
    }

    #[test]
    fn crud_publisher_id_resolves_for_all_file_variants() {
        let (_guard, pool) = setup_test_db();

        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);
        let publication = create_pdf_publication(pool.as_ref(), work.work_id);

        let frontcover_new_file = make_new_frontcover_file(
            work.work_id,
            format!("10.1234/{}/cover.jpg", Uuid::new_v4()),
        );
        let publication_new_file = make_new_publication_file(
            publication.publication_id,
            format!("10.1234/{}/publication.pdf", Uuid::new_v4()),
        );

        assert_eq!(
            frontcover_new_file.publisher_id(pool.as_ref()).unwrap(),
            publisher.publisher_id
        );
        assert_eq!(
            publication_new_file.publisher_id(pool.as_ref()).unwrap(),
            publisher.publisher_id
        );

        let frontcover_file =
            File::create(pool.as_ref(), &frontcover_new_file).expect("Failed to create file");
        let publication_upload = FileUpload::create(
            pool.as_ref(),
            &make_new_publication_upload(publication.publication_id, "pdf"),
        )
        .expect("Failed to create file upload");

        assert_eq!(
            frontcover_file.publisher_id(pool.as_ref()).unwrap(),
            publisher.publisher_id
        );
        assert_eq!(
            publication_upload.publisher_id(pool.as_ref()).unwrap(),
            publisher.publisher_id
        );

        let invalid_new_file = NewFile {
            file_type: FileType::Frontcover,
            work_id: None,
            publication_id: None,
            additional_resource_id: None,
            work_featured_video_id: None,
            object_key: "invalid.jpg".to_string(),
            cdn_url: "https://cdn.example.org/invalid.jpg".to_string(),
            mime_type: "image/jpeg".to_string(),
            bytes: 1,
            sha256: TEST_SHA256_HEX.to_string(),
        };
        assert_eq!(
            invalid_new_file.publisher_id(pool.as_ref()).unwrap_err(),
            ThothError::FileMissingWorkOrPublicationId
        );

        let invalid_upload = NewFileUpload {
            file_type: FileType::Publication,
            work_id: None,
            publication_id: None,
            additional_resource_id: None,
            work_featured_video_id: None,
            declared_mime_type: "application/pdf".to_string(),
            declared_extension: "pdf".to_string(),
            declared_sha256: TEST_SHA256_HEX.to_string(),
        };
        assert_eq!(
            invalid_upload.publisher_id(pool.as_ref()).unwrap_err(),
            ThothError::FileUploadMissingWorkOrPublicationId
        );
    }

    #[test]
    fn crud_file_upload_helpers_load_scope_and_canonical_key() {
        let (_guard, pool) = setup_test_db();

        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);
        let publication = create_pdf_publication(pool.as_ref(), work.work_id);

        let publication_upload = FileUpload::create(
            pool.as_ref(),
            &make_new_publication_upload(publication.publication_id, "pdf"),
        )
        .expect("Failed to create publication upload");
        let frontcover_upload = FileUpload::create(
            pool.as_ref(),
            &make_new_frontcover_upload(work.work_id, "jpg"),
        )
        .expect("Failed to create frontcover upload");

        let ctx = test_context(pool.clone(), "file-user");

        let (loaded_work, loaded_publication, loaded_resource, loaded_featured_video) =
            publication_upload
                .load_scope(&ctx)
                .expect("Failed to load publication upload scope");
        assert_eq!(loaded_work.work_id, work.work_id);
        assert_eq!(
            loaded_publication
                .expect("Expected publication to be loaded")
                .publication_id,
            publication.publication_id
        );
        assert!(loaded_resource.is_none());
        assert!(loaded_featured_video.is_none());

        let (loaded_work, loaded_publication, loaded_resource, loaded_featured_video) =
            frontcover_upload
                .load_scope(&ctx)
                .expect("Failed to load frontcover upload scope");
        assert_eq!(loaded_work.work_id, work.work_id);
        assert!(loaded_publication.is_none());
        assert!(loaded_resource.is_none());
        assert!(loaded_featured_video.is_none());

        let doi = Doi::from_str("https://doi.org/10.1234/AbC/Def").expect("Failed to parse DOI");
        let loaded_publication_for_key = Some(publication.clone());
        assert_eq!(
            publication_upload
                .canonical_key(&doi, loaded_publication_for_key.as_ref())
                .unwrap(),
            "10.1234/abc/def.pdf"
        );
        assert_eq!(
            frontcover_upload.canonical_key(&doi, None).unwrap(),
            "10.1234/abc/def_frontcover.jpg"
        );

        // Front covers always canonicalize to `.jpg`, even when declared as `.jpeg`.
        let other_work = create_work(pool.as_ref(), &imprint);
        let jpeg_declared_upload = FileUpload::create(
            pool.as_ref(),
            &make_new_frontcover_upload(other_work.work_id, "jpeg"),
        )
        .expect("Failed to create jpeg-declared frontcover upload");
        assert_eq!(
            jpeg_declared_upload.canonical_key(&doi, None).unwrap(),
            "10.1234/abc/def_frontcover.jpg"
        );
    }

    #[test]
    fn crud_persist_file_record_creates_and_updates_existing_file() {
        let (_guard, pool) = setup_test_db();

        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);

        let org_id = publisher
            .zitadel_id
            .clone()
            .expect("publisher missing zitadel id");
        let user = test_user_with_role("file-user", Role::CdnWrite, &org_id);
        let ctx = test_context_with_user(pool.clone(), user);

        let upload = FileUpload::create(
            pool.as_ref(),
            &make_new_frontcover_upload(work.work_id, "jpg"),
        )
        .expect("Failed to create upload");

        let first_key = "10.1234/abc/def_frontcover.jpg";
        let first_url = "https://cdn.example.org/10.1234/abc/def_frontcover.jpg";

        let (created_file, old_key) = upload
            .persist_file_record(&ctx, first_key, first_url, "image/jpeg", 1024)
            .expect("Failed to create initial file record");
        assert!(old_key.is_none());
        assert_eq!(created_file.object_key, first_key);
        assert_eq!(created_file.cdn_url, first_url);
        assert_eq!(created_file.mime_type, "image/jpeg");
        assert_eq!(created_file.bytes, 1024);

        let second_key = "10.1234/abc/def_frontcover_v2.jpg";
        let second_url = "https://cdn.example.org/10.1234/abc/def_frontcover_v2.jpg";

        let (updated_file, old_key) = upload
            .persist_file_record(&ctx, second_key, second_url, "image/webp", 2048)
            .expect("Failed to update existing file record");
        assert_eq!(old_key.as_deref(), Some(first_key));
        assert_eq!(updated_file.file_id, created_file.file_id);
        assert_eq!(updated_file.object_key, second_key);
        assert_eq!(updated_file.cdn_url, second_url);
        assert_eq!(updated_file.mime_type, "image/webp");
        assert_eq!(updated_file.bytes, 2048);

        let persisted = File::from_work_id(pool.as_ref(), &work.work_id)
            .expect("Failed to reload file by work id")
            .expect("Expected persisted frontcover");
        assert_eq!(persisted.file_id, created_file.file_id);
        assert_eq!(persisted.object_key, second_key);
    }

    #[test]
    fn crud_sync_related_metadata_updates_work_cover_url_for_frontcover() {
        let (_guard, pool) = setup_test_db();

        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);

        let org_id = publisher
            .zitadel_id
            .clone()
            .expect("publisher missing zitadel id");
        let user = test_user_with_role("file-user", Role::PublisherUser, &org_id);
        let ctx = test_context_with_user(pool.clone(), user);

        let upload = FileUpload::create(
            pool.as_ref(),
            &make_new_frontcover_upload(work.work_id, "jpg"),
        )
        .expect("Failed to create upload");

        let cover_url = "https://cdn.example.org/10.1234/abc/def_frontcover.jpg";
        upload
            .sync_related_metadata(&ctx, &work, cover_url, "checksum", None)
            .expect("Failed to sync frontcover metadata");

        let refreshed_work = Work::from_id(pool.as_ref(), &work.work_id)
            .expect("Failed to reload work after metadata sync");
        assert_eq!(refreshed_work.cover_url.as_deref(), Some(cover_url));
    }

    #[test]
    fn crud_sync_related_metadata_updates_featured_video_url_and_dimensions() {
        let (_guard, pool) = setup_test_db();

        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);
        let featured_video = create_work_featured_video(pool.as_ref(), work.work_id);

        let org_id = publisher
            .zitadel_id
            .clone()
            .expect("publisher missing zitadel id");
        let user = test_user_with_role("file-user", Role::PublisherUser, &org_id);
        let ctx = test_context_with_user(pool.clone(), user);

        let upload = FileUpload::create(
            pool.as_ref(),
            &NewFileUpload {
                file_type: FileType::WorkFeaturedVideo,
                work_id: None,
                publication_id: None,
                additional_resource_id: None,
                work_featured_video_id: Some(featured_video.work_featured_video_id),
                declared_mime_type: "video/mp4".to_string(),
                declared_extension: "mp4".to_string(),
                declared_sha256: TEST_SHA256_HEX.to_string(),
            },
        )
        .expect("Failed to create upload");

        let video_url = "https://cdn.example.org/10.1234/abc/def/resources/video.mp4";
        upload
            .sync_related_metadata(&ctx, &work, video_url, "checksum", Some((1280, 720)))
            .expect("Failed to sync featured-video metadata");

        let refreshed = crate::model::work_featured_video::WorkFeaturedVideo::from_id(
            pool.as_ref(),
            &featured_video.work_featured_video_id,
        )
        .expect("Failed to reload featured video after metadata sync");
        assert_eq!(refreshed.url.as_deref(), Some(video_url));
        assert_eq!(refreshed.width, 1280);
        assert_eq!(refreshed.height, 720);
    }

    #[test]
    fn cleanup_candidates_for_publication_includes_file_and_pending_upload() {
        let (_guard, pool) = setup_test_db();
        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);
        let publication = create_pdf_publication(pool.as_ref(), work.work_id);

        let object_key = format!("10.1234/{}/publication.pdf", Uuid::new_v4());
        File::create(
            pool.as_ref(),
            &make_new_publication_file(publication.publication_id, &object_key),
        )
        .expect("Failed to create publication file");
        let upload = FileUpload::create(
            pool.as_ref(),
            &make_new_publication_upload(publication.publication_id, "pdf"),
        )
        .expect("Failed to create publication upload");

        let candidates =
            File::cleanup_candidates_for_publication(pool.as_ref(), &publication.publication_id)
                .expect("Failed to load publication cleanup candidates");
        assert_eq!(candidates.len(), 2);
        assert!(candidates
            .iter()
            .any(|c| c.file_type == FileType::Publication && c.object_key == object_key));
        assert!(candidates
            .iter()
            .any(|c| c.file_type == FileType::Publication
                && c.object_key == temp_key(&upload.file_upload_id)));
    }

    #[test]
    fn cleanup_candidates_for_additional_resource_limits_to_target_resource() {
        let (_guard, pool) = setup_test_db();
        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);
        let other_work = create_work(pool.as_ref(), &imprint);
        let target_resource = create_additional_resource(pool.as_ref(), work.work_id);
        let other_resource = create_additional_resource(pool.as_ref(), other_work.work_id);

        let target_key = format!("10.1234/{}/resources/target.json", Uuid::new_v4());
        let other_key = format!("10.1234/{}/resources/other.json", Uuid::new_v4());

        File::create(
            pool.as_ref(),
            &make_new_additional_resource_file(target_resource.additional_resource_id, &target_key),
        )
        .expect("Failed to create target additional-resource file");
        File::create(
            pool.as_ref(),
            &make_new_additional_resource_file(other_resource.additional_resource_id, &other_key),
        )
        .expect("Failed to create non-target additional-resource file");

        let target_upload = FileUpload::create(
            pool.as_ref(),
            &make_new_additional_resource_upload(target_resource.additional_resource_id, "json"),
        )
        .expect("Failed to create target additional-resource upload");
        let other_upload = FileUpload::create(
            pool.as_ref(),
            &make_new_additional_resource_upload(other_resource.additional_resource_id, "json"),
        )
        .expect("Failed to create non-target additional-resource upload");

        let candidates = File::cleanup_candidates_for_additional_resource(
            pool.as_ref(),
            &target_resource.additional_resource_id,
        )
        .expect("Failed to load additional-resource cleanup candidates");

        assert_eq!(candidates.len(), 2);
        assert!(candidates.iter().any(|c| c.object_key == target_key));
        assert!(candidates
            .iter()
            .any(|c| c.object_key == temp_key(&target_upload.file_upload_id)));
        assert!(!candidates.iter().any(|c| c.object_key == other_key));
        assert!(!candidates
            .iter()
            .any(|c| c.object_key == temp_key(&other_upload.file_upload_id)));
    }

    #[test]
    fn cleanup_candidates_for_work_featured_video_limits_to_target_video() {
        let (_guard, pool) = setup_test_db();
        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);
        let other_work = create_work(pool.as_ref(), &imprint);
        let target_video = create_work_featured_video(pool.as_ref(), work.work_id);
        let other_video = create_work_featured_video(pool.as_ref(), other_work.work_id);

        let target_key = format!("10.1234/{}/resources/target.mp4", Uuid::new_v4());
        let other_key = format!("10.1234/{}/resources/other.mp4", Uuid::new_v4());

        File::create(
            pool.as_ref(),
            &make_new_work_featured_video_file(target_video.work_featured_video_id, &target_key),
        )
        .expect("Failed to create target featured-video file");
        File::create(
            pool.as_ref(),
            &make_new_work_featured_video_file(other_video.work_featured_video_id, &other_key),
        )
        .expect("Failed to create non-target featured-video file");

        let target_upload = FileUpload::create(
            pool.as_ref(),
            &make_new_work_featured_video_upload(target_video.work_featured_video_id, "mp4"),
        )
        .expect("Failed to create target featured-video upload");
        let other_upload = FileUpload::create(
            pool.as_ref(),
            &make_new_work_featured_video_upload(other_video.work_featured_video_id, "mp4"),
        )
        .expect("Failed to create non-target featured-video upload");

        let candidates = File::cleanup_candidates_for_work_featured_video(
            pool.as_ref(),
            &target_video.work_featured_video_id,
        )
        .expect("Failed to load featured-video cleanup candidates");

        assert_eq!(candidates.len(), 2);
        assert!(candidates.iter().any(|c| c.object_key == target_key));
        assert!(candidates
            .iter()
            .any(|c| c.object_key == temp_key(&target_upload.file_upload_id)));
        assert!(!candidates.iter().any(|c| c.object_key == other_key));
        assert!(!candidates
            .iter()
            .any(|c| c.object_key == temp_key(&other_upload.file_upload_id)));
    }

    #[test]
    fn cleanup_candidates_for_work_collects_all_linked_files_and_pending_uploads() {
        let (_guard, pool) = setup_test_db();
        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);
        let publication = create_pdf_publication(pool.as_ref(), work.work_id);
        let additional_resource = create_additional_resource(pool.as_ref(), work.work_id);
        let featured_video = create_work_featured_video(pool.as_ref(), work.work_id);

        let resource_key = format!("10.1234/{}/resources/resource.mp4", Uuid::new_v4());
        let featured_video_key = format!("10.1234/{}/resources/featured.mp4", Uuid::new_v4());
        let publication_key = format!("10.1234/{}/publication.pdf", Uuid::new_v4());
        let cover_key = format!("10.1234/{}/cover.jpg", Uuid::new_v4());

        File::create(
            pool.as_ref(),
            &make_new_frontcover_file(work.work_id, &cover_key),
        )
        .expect("Failed to create frontcover file");
        File::create(
            pool.as_ref(),
            &make_new_publication_file(publication.publication_id, &publication_key),
        )
        .expect("Failed to create publication file");
        File::create(
            pool.as_ref(),
            &make_new_additional_resource_file(
                additional_resource.additional_resource_id,
                &resource_key,
            ),
        )
        .expect("Failed to create additional-resource file");
        File::create(
            pool.as_ref(),
            &make_new_work_featured_video_file(
                featured_video.work_featured_video_id,
                &featured_video_key,
            ),
        )
        .expect("Failed to create featured-video file");
        let cover_upload = FileUpload::create(
            pool.as_ref(),
            &make_new_frontcover_upload(work.work_id, "jpg"),
        )
        .expect("Failed to create frontcover upload");
        let publication_upload = FileUpload::create(
            pool.as_ref(),
            &make_new_publication_upload(publication.publication_id, "pdf"),
        )
        .expect("Failed to create publication upload");
        let resource_upload = FileUpload::create(
            pool.as_ref(),
            &make_new_additional_resource_upload(
                additional_resource.additional_resource_id,
                "json",
            ),
        )
        .expect("Failed to create additional-resource upload");
        let featured_video_upload = FileUpload::create(
            pool.as_ref(),
            &make_new_work_featured_video_upload(featured_video.work_featured_video_id, "mp4"),
        )
        .expect("Failed to create featured-video upload");

        let candidates = File::cleanup_candidates_for_work(pool.as_ref(), &work.work_id)
            .expect("Failed to load");

        assert_eq!(candidates.len(), 8);
        assert!(candidates.iter().any(|c| c.object_key == cover_key));
        assert!(candidates.iter().any(|c| c.object_key == publication_key));
        assert!(candidates.iter().any(|c| c.object_key == resource_key));
        assert!(candidates
            .iter()
            .any(|c| c.object_key == featured_video_key));
        assert!(candidates
            .iter()
            .any(|c| c.object_key == temp_key(&cover_upload.file_upload_id)));
        assert!(candidates
            .iter()
            .any(|c| c.object_key == temp_key(&publication_upload.file_upload_id)));
        assert!(candidates
            .iter()
            .any(|c| c.object_key == temp_key(&resource_upload.file_upload_id)));
        assert!(candidates
            .iter()
            .any(|c| c.object_key == temp_key(&featured_video_upload.file_upload_id)));
    }

    // A digital publication's canonical Thoth location needs both a landing page
    // and a full-text URL. The landing page is taken from work.landing_page, so a
    // null there must make precheck_related_metadata reject the upload BEFORE any
    // S3 copy or file-record insert, rather than letting complete_file_upload
    // leave an orphaned record/object when the later location upsert fails.
    #[test]
    fn crud_precheck_related_metadata_requires_landing_page_for_digital_publication() {
        let (_guard, pool) = setup_test_db();

        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint); // landing_page: None
        let publication = create_pdf_publication(pool.as_ref(), work.work_id);

        let org_id = publisher
            .zitadel_id
            .clone()
            .expect("publisher missing zitadel id");
        let user = test_user_with_role("file-user", Role::CdnWrite, &org_id);
        let ctx = test_context_with_user(pool.clone(), user);

        let upload = FileUpload::create(
            pool.as_ref(),
            &make_new_publication_upload(publication.publication_id, "pdf"),
        )
        .expect("Failed to create publication upload");

        let cdn_url = "https://cdn.example.org/10.1234/abc/def.pdf";

        // No landing page -> incomplete canonical location -> reject up front.
        let result = upload.precheck_related_metadata(&ctx, &work, cdn_url);
        assert!(matches!(result, Err(ThothError::LocationUrlError)));

        // With a landing page present, precheck passes (both URLs available).
        let mut work_with_landing_page = work.clone();
        work_with_landing_page.landing_page = Some("https://example.org/landing".to_string());
        upload
            .precheck_related_metadata(&ctx, &work_with_landing_page, cdn_url)
            .expect("precheck should pass once a landing page is present");
    }

    fn report_test_context(
        pool: &std::sync::Arc<crate::db::PgPool>,
        publisher: &crate::model::publisher::Publisher,
    ) -> crate::graphql::Context {
        let org_id = publisher
            .zitadel_id
            .clone()
            .expect("publisher missing zitadel id");
        test_context_with_user(
            pool.clone(),
            test_user_with_role("file-user", Role::CdnWrite, &org_id),
        )
    }

    #[test]
    fn accessibility_report_upload_loads_scope_and_builds_readable_key() {
        let (_guard, pool) = setup_test_db();

        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);
        let publication = create_pdf_publication(pool.as_ref(), work.work_id);
        let ctx = report_test_context(&pool, &publisher);

        let upload = FileUpload::create(
            pool.as_ref(),
            &make_new_accessibility_report_upload(publication.publication_id, "htm", "text/html"),
        )
        .expect("Failed to create report upload");

        let (loaded_work, loaded_publication, loaded_resource, loaded_featured_video) = upload
            .load_scope(&ctx)
            .expect("Failed to load report upload scope");
        assert_eq!(loaded_work.work_id, work.work_id);
        assert_eq!(
            loaded_publication
                .as_ref()
                .expect("Expected publication to be loaded")
                .publication_id,
            publication.publication_id
        );
        assert!(loaded_resource.is_none());
        assert!(loaded_featured_video.is_none());

        // `<doi>_<publication type>_accessibility-report.<ext>`, with `.htm` stored as `.html`.
        let doi = Doi::from_str("https://doi.org/10.1234/AbC/Def").expect("Failed to parse DOI");
        assert_eq!(
            upload
                .canonical_key(&doi, loaded_publication.as_ref())
                .unwrap(),
            "10.1234/abc/def_pdf_accessibility-report.html"
        );

        // The key names the upload's own publication, so it cannot be built without it
        // or from another publication.
        assert_eq!(
            upload.canonical_key(&doi, None).unwrap_err(),
            ThothError::AccessibilityReportFileUploadMissingPublicationId
        );
        let other_work = create_work(pool.as_ref(), &imprint);
        let other_publication = create_pdf_publication(pool.as_ref(), other_work.work_id);
        assert_eq!(
            upload
                .canonical_key(&doi, Some(&other_publication))
                .unwrap_err(),
            ThothError::AccessibilityReportFileUploadMissingPublicationId
        );
    }

    #[test]
    fn accessibility_report_file_is_kept_apart_from_the_publication_file() {
        let (_guard, pool) = setup_test_db();

        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);
        let publication = create_pdf_publication(pool.as_ref(), work.work_id);
        let ctx = report_test_context(&pool, &publisher);

        let publication_file = File::create(
            pool.as_ref(),
            &make_new_publication_file(publication.publication_id, "10.1234/abc/def.pdf"),
        )
        .expect("Failed to create publication file");

        assert!(File::accessibility_report_from_publication_id(
            pool.as_ref(),
            &publication.publication_id
        )
        .expect("Failed to query report file")
        .is_none());

        let upload = FileUpload::create(
            pool.as_ref(),
            &make_new_accessibility_report_upload(publication.publication_id, "html", "text/html"),
        )
        .expect("Failed to create report upload");

        // First upload creates a second file row for the publication.
        let first_key = "10.1234/abc/def_pdf_accessibility-report.html";
        let first_url = "https://cdn.example.org/10.1234/abc/def_pdf_accessibility-report.html";
        let (report_file, old_key) = upload
            .persist_file_record(&ctx, first_key, first_url, "text/html", 512)
            .expect("Failed to create report file record");
        assert!(old_key.is_none());
        assert_ne!(report_file.file_id, publication_file.file_id);
        assert_eq!(report_file.file_type, FileType::AccessibilityReport);
        assert_eq!(report_file.publication_id, Some(publication.publication_id));

        // A replacement in the other format updates that row and reports the old key.
        let pdf_upload = FileUpload::create(
            pool.as_ref(),
            &make_new_accessibility_report_upload(
                publication.publication_id,
                "pdf",
                "application/pdf",
            ),
        )
        .expect("Failed to create replacement upload");
        let second_key = "10.1234/abc/def_pdf_accessibility-report.pdf";
        let second_url = "https://cdn.example.org/10.1234/abc/def_pdf_accessibility-report.pdf";
        let (replaced_file, old_key) = pdf_upload
            .persist_file_record(&ctx, second_key, second_url, "application/pdf", 4096)
            .expect("Failed to replace report file record");
        assert_eq!(old_key.as_deref(), Some(first_key));
        assert_eq!(replaced_file.file_id, report_file.file_id);
        assert_eq!(replaced_file.object_key, second_key);
        assert_eq!(replaced_file.mime_type, "application/pdf");

        // Each lookup still finds its own file.
        let found_report = File::accessibility_report_from_publication_id(
            pool.as_ref(),
            &publication.publication_id,
        )
        .expect("Failed to query report file")
        .expect("Expected report file");
        assert_eq!(found_report.file_id, report_file.file_id);
        let found_publication_file =
            File::from_publication_id(pool.as_ref(), &publication.publication_id)
                .expect("Failed to query publication file")
                .expect("Expected publication file");
        assert_eq!(found_publication_file.file_id, publication_file.file_id);
        assert_eq!(found_publication_file.object_key, "10.1234/abc/def.pdf");
    }

    #[test]
    fn accessibility_report_rows_obey_database_rules() {
        let (_guard, pool) = setup_test_db();

        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);
        let publication = create_pdf_publication(pool.as_ref(), work.work_id);

        File::create(
            pool.as_ref(),
            &make_new_accessibility_report_file(
                publication.publication_id,
                "10.1234/abc/def_pdf_accessibility-report.html",
            ),
        )
        .expect("Failed to create report file");

        // One report per publication.
        let duplicate = File::create(
            pool.as_ref(),
            &make_new_accessibility_report_file(
                publication.publication_id,
                "10.1234/abc/def_pdf_accessibility-report.pdf",
            ),
        );
        assert_eq!(
            duplicate.unwrap_err(),
            ThothError::DatabaseConstraintError(
                "An accessibility report file for this publication already exists.".into()
            )
        );

        // A report belongs to a publication and to nothing else.
        let mut without_publication = make_new_accessibility_report_file(
            publication.publication_id,
            "10.1234/abc/other_accessibility-report.html",
        );
        without_publication.publication_id = None;
        without_publication.work_id = Some(work.work_id);
        assert!(File::create(pool.as_ref(), &without_publication).is_err());

        let mut upload_without_publication =
            make_new_accessibility_report_upload(publication.publication_id, "html", "text/html");
        upload_without_publication.publication_id = None;
        upload_without_publication.work_id = Some(work.work_id);
        assert!(FileUpload::create(pool.as_ref(), &upload_without_publication).is_err());

        let mut upload_with_work =
            make_new_accessibility_report_upload(publication.publication_id, "html", "text/html");
        upload_with_work.work_id = Some(work.work_id);
        assert!(FileUpload::create(pool.as_ref(), &upload_with_work).is_err());

        // Several pending uploads for one publication are allowed.
        for _ in 0..2 {
            FileUpload::create(
                pool.as_ref(),
                &make_new_accessibility_report_upload(
                    publication.publication_id,
                    "html",
                    "text/html",
                ),
            )
            .expect("Failed to create pending report upload");
        }
    }

    #[test]
    fn accessibility_report_sync_sets_the_publication_report_url() {
        let (_guard, pool) = setup_test_db();

        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);
        let publication = create_pdf_publication(pool.as_ref(), work.work_id);
        let ctx = report_test_context(&pool, &publisher);

        let upload = FileUpload::create(
            pool.as_ref(),
            &make_new_accessibility_report_upload(publication.publication_id, "html", "text/html"),
        )
        .expect("Failed to create report upload");

        let report_url = "https://cdn.example.org/10.1234/abc/def_pdf_accessibility-report.html";
        // The pre-check passes even for a work with no landing page: the report
        // sets no location.
        upload
            .precheck_related_metadata(&ctx, &work, report_url)
            .expect("precheck should pass for a report");
        upload
            .sync_related_metadata(&ctx, &work, report_url, "checksum", None)
            .expect("Failed to sync report metadata");

        let refreshed = Publication::from_id(pool.as_ref(), &publication.publication_id)
            .expect("Failed to reload publication");
        assert_eq!(
            refreshed.accessibility_report_url.as_deref(),
            Some(report_url)
        );
        // Nothing else on the publication changed, and no location was created.
        assert_eq!(refreshed.publication_type, publication.publication_type);
        assert_eq!(refreshed.isbn, publication.isbn);
        assert_eq!(
            refreshed.accessibility_standard,
            publication.accessibility_standard
        );
        let refreshed_work =
            Work::from_id(pool.as_ref(), &work.work_id).expect("Failed to reload work");
        assert_eq!(refreshed_work.cover_url, work.cover_url);
    }

    // A publication's type can change, so another publication of the work may
    // still hold the key a new report would get. The check must refuse BEFORE
    // the S3 copy, which would otherwise overwrite the other report.
    #[test]
    fn accessibility_report_upload_refuses_a_key_another_file_holds() {
        let (_guard, pool) = setup_test_db();

        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);
        let publication = create_pdf_publication(pool.as_ref(), work.work_id);
        let other_work = create_work(pool.as_ref(), &imprint);
        let other_publication = create_pdf_publication(pool.as_ref(), other_work.work_id);

        let key = "10.1234/abc/def_pdf_accessibility-report.html";
        let mut held = make_new_accessibility_report_file(publication.publication_id, key);
        // The key decides, not the address: the CDN domain may have changed since.
        held.cdn_url = format!("https://old-cdn.example.org/{key}");
        File::create(pool.as_ref(), &held).expect("Failed to create report file");
        let publication_file_key = "10.1234/abc/def.pdf";
        File::create(
            pool.as_ref(),
            &make_new_publication_file(publication.publication_id, publication_file_key),
        )
        .expect("Failed to create publication file");

        // The holder itself may replace its report under the same key.
        let own_upload = FileUpload::create(
            pool.as_ref(),
            &make_new_accessibility_report_upload(publication.publication_id, "html", "text/html"),
        )
        .expect("Failed to create report upload");
        own_upload
            .ensure_canonical_key_is_free(pool.as_ref(), key)
            .expect("the holder may replace its own report");

        // Another publication may not take it, nor a key a file of another type holds.
        let other_upload = FileUpload::create(
            pool.as_ref(),
            &make_new_accessibility_report_upload(
                other_publication.publication_id,
                "html",
                "text/html",
            ),
        )
        .expect("Failed to create report upload");
        for held_key in [key, publication_file_key] {
            assert_eq!(
                other_upload
                    .ensure_canonical_key_is_free(pool.as_ref(), held_key)
                    .unwrap_err(),
                ThothError::DatabaseConstraintError(
                    "A file with this object key already exists.".into()
                )
            );
        }
        other_upload
            .ensure_canonical_key_is_free(
                pool.as_ref(),
                "10.1234/abc/def_epub_accessibility-report.html",
            )
            .expect("a free key passes");

        // Other file types keep their behaviour: no check.
        let publication_upload = FileUpload::create(
            pool.as_ref(),
            &make_new_publication_upload(other_publication.publication_id, "pdf"),
        )
        .expect("Failed to create publication upload");
        publication_upload
            .ensure_canonical_key_is_free(pool.as_ref(), publication_file_key)
            .expect("publication uploads are not checked");
    }

    #[test]
    fn deleting_an_accessibility_report_clears_only_its_own_url() {
        let (_guard, pool) = setup_test_db();

        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let ctx = report_test_context(&pool, &publisher);

        // The publication points at the hosted report: the URL is cleared.
        let work = create_work(pool.as_ref(), &imprint);
        let publication = create_pdf_publication(pool.as_ref(), work.work_id);
        let upload = FileUpload::create(
            pool.as_ref(),
            &make_new_accessibility_report_upload(publication.publication_id, "html", "text/html"),
        )
        .expect("Failed to create report upload");
        let key = "10.1234/abc/def_pdf_accessibility-report.html";
        let url = "https://cdn.example.org/10.1234/abc/def_pdf_accessibility-report.html";
        let (file, _) = upload
            .persist_file_record(&ctx, key, url, "text/html", 512)
            .expect("Failed to create report file record");
        upload
            .sync_related_metadata(&ctx, &work, url, "checksum", None)
            .expect("Failed to sync report metadata");
        let publication = Publication::from_id(pool.as_ref(), &publication.publication_id)
            .expect("Failed to reload publication");

        let deleted = file
            .delete_accessibility_report(&ctx, &publication)
            .expect("Failed to delete report");
        assert_eq!(deleted.object_key, key);
        assert!(File::accessibility_report_from_publication_id(
            pool.as_ref(),
            &publication.publication_id
        )
        .expect("Failed to query report file")
        .is_none());
        let refreshed = Publication::from_id(pool.as_ref(), &publication.publication_id)
            .expect("Failed to reload publication");
        assert!(refreshed.accessibility_report_url.is_none());

        // The publisher has since pointed the URL elsewhere: it is kept.
        let other_work = create_work(pool.as_ref(), &imprint);
        let other_publication = create_pdf_publication(pool.as_ref(), other_work.work_id);
        let other_file = File::create(
            pool.as_ref(),
            &make_new_accessibility_report_file(
                other_publication.publication_id,
                "10.1234/abc/other_pdf_accessibility-report.html",
            ),
        )
        .expect("Failed to create report file");
        let external_url = "https://publisher.example.org/reports/other.html";
        let other_publication = other_publication
            .update(
                &ctx,
                &crate::model::file::crud::accessibility_report_url_patch(
                    &other_publication,
                    Some(external_url.to_string()),
                ),
            )
            .expect("Failed to set external report URL");

        // A report cannot be deleted through another publication.
        assert_eq!(
            other_file
                .clone()
                .delete_accessibility_report(&ctx, &publication)
                .unwrap_err(),
            ThothError::AccessibilityReportFileUploadMissingPublicationId
        );

        other_file
            .delete_accessibility_report(&ctx, &other_publication)
            .expect("Failed to delete report");
        let refreshed = Publication::from_id(pool.as_ref(), &other_publication.publication_id)
            .expect("Failed to reload publication");
        assert_eq!(
            refreshed.accessibility_report_url.as_deref(),
            Some(external_url)
        );

        // Only a report can be removed this way.
        let publication_file = File::create(
            pool.as_ref(),
            &make_new_publication_file(other_publication.publication_id, "10.1234/abc/other.pdf"),
        )
        .expect("Failed to create publication file");
        assert!(publication_file
            .delete_accessibility_report(&ctx, &other_publication)
            .is_err());
        assert!(
            File::from_publication_id(pool.as_ref(), &other_publication.publication_id)
                .expect("Failed to query publication file")
                .is_some()
        );
    }

    #[test]
    fn deleting_a_publication_removes_its_accessibility_report_rows() {
        let (_guard, pool) = setup_test_db();

        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);
        let publication = create_pdf_publication(pool.as_ref(), work.work_id);

        let file = File::create(
            pool.as_ref(),
            &make_new_accessibility_report_file(
                publication.publication_id,
                "10.1234/abc/def_pdf_accessibility-report.html",
            ),
        )
        .expect("Failed to create report file");
        let upload = FileUpload::create(
            pool.as_ref(),
            &make_new_accessibility_report_upload(publication.publication_id, "html", "text/html"),
        )
        .expect("Failed to create report upload");

        // The stored object and the pending upload are both in the publication's cleanup.
        let candidates =
            File::cleanup_candidates_for_publication(pool.as_ref(), &publication.publication_id)
                .expect("Failed to load cleanup candidates");
        assert_eq!(candidates.len(), 2);
        assert!(candidates.iter().any(
            |c| c.file_type == FileType::AccessibilityReport && c.object_key == file.object_key
        ));
        assert!(candidates
            .iter()
            .any(|c| c.file_type == FileType::AccessibilityReport
                && c.object_key == temp_key(&upload.file_upload_id)));

        publication
            .delete(pool.as_ref())
            .expect("Failed to delete publication");
        assert!(File::from_id(pool.as_ref(), &file.file_id).is_err());
        assert!(FileUpload::from_id(pool.as_ref(), &upload.file_upload_id).is_err());
    }
}

#[cfg(feature = "backend")]
mod migration {
    use super::*;
    use crate::db::MIGRATIONS;
    use crate::model::tests::db::{
        create_imprint, create_publisher, create_work, setup_test_db, test_db_url,
    };
    use crate::model::Crud;
    use diesel::connection::SimpleConnection;
    use diesel::sql_types::BigInt;
    use diesel::{sql_query, Connection, PgConnection, QueryableByName, RunQueryDsl};
    use diesel_migrations::MigrationHarness;

    /// The Diesel version of `thoth-api/migrations/20261219_v1.21.0`, which adds
    /// the accessibility report rules.
    const REPORT_RULES_MIGRATION_VERSION: &str = "20261219";

    #[derive(QueryableByName)]
    struct Count {
        #[diesel(sql_type = BigInt)]
        count: i64,
    }

    fn count(connection: &mut PgConnection, sql: &str) -> i64 {
        sql_query(format!("SELECT COUNT(*) AS count FROM {sql}"))
            .get_result::<Count>(connection)
            .expect("Failed to count rows")
            .count
    }

    /// Re-applies every pending migration when dropped, so a failed assertion
    /// cannot leave the shared test database behind the head for later tests.
    struct Reapply(PgConnection);

    impl Drop for Reapply {
        fn drop(&mut self) {
            let _ = self.0.run_pending_migrations(MIGRATIONS);
        }
    }

    /// Revert migrations down to and including the report rules migration,
    /// whatever landed after it.
    fn revert_through_report_rules(connection: &mut PgConnection) {
        loop {
            let reverted = connection
                .revert_last_migration(MIGRATIONS)
                .expect("Failed to revert migration")
                .to_string();
            if reverted == REPORT_RULES_MIGRATION_VERSION {
                return;
            }
        }
    }

    fn insert_report_sql(publication_id: Uuid, object_key: &str) -> String {
        format!(
            "INSERT INTO file (file_type, publication_id, object_key, cdn_url, mime_type, bytes, sha256) \
             VALUES ('accessibility_report', '{publication_id}', '{object_key}', \
             'https://cdn.example.org/{object_key}', 'text/html', 512, '{TEST_SHA256_HEX}')"
        )
    }

    #[test]
    fn report_rules_migration_reverts_and_reapplies_on_empty_and_populated_tables() {
        let (_guard, pool) = setup_test_db();
        let mut reapply = Reapply(
            PgConnection::establish(&test_db_url())
                .expect("Failed to connect to the test database"),
        );

        // Empty tables: down and up both run.
        revert_through_report_rules(&mut reapply.0);
        reapply
            .0
            .run_pending_migrations(MIGRATIONS)
            .expect("Failed to reapply migrations on empty tables");

        // Populated tables: one file and one pending upload of every kind the
        // publication can have, and a front cover.
        let publisher = create_publisher(pool.as_ref());
        let imprint = create_imprint(pool.as_ref(), &publisher);
        let work = create_work(pool.as_ref(), &imprint);
        let publication = create_pdf_publication(pool.as_ref(), work.work_id);
        let publication_id = publication.publication_id;
        File::create(
            pool.as_ref(),
            &make_new_frontcover_file(work.work_id, "10.1234/abc/def_frontcover.jpg"),
        )
        .expect("Failed to create frontcover file");
        File::create(
            pool.as_ref(),
            &make_new_publication_file(publication_id, "10.1234/abc/def.pdf"),
        )
        .expect("Failed to create publication file");
        File::create(
            pool.as_ref(),
            &make_new_accessibility_report_file(
                publication_id,
                "10.1234/abc/def_pdf_accessibility-report.html",
            ),
        )
        .expect("Failed to create report file");
        FileUpload::create(
            pool.as_ref(),
            &make_new_publication_upload(publication_id, "pdf"),
        )
        .expect("Failed to create publication upload");
        FileUpload::create(
            pool.as_ref(),
            &make_new_accessibility_report_upload(publication_id, "html", "text/html"),
        )
        .expect("Failed to create report upload");
        drop(pool);

        // Down removes the report records only, and restores the old rules.
        revert_through_report_rules(&mut reapply.0);
        let connection = &mut reapply.0;
        assert_eq!(count(connection, "file"), 2);
        assert_eq!(
            count(connection, "file WHERE file_type = 'accessibility_report'"),
            0
        );
        assert_eq!(count(connection, "file_upload"), 1);
        assert_eq!(
            count(
                connection,
                "pg_indexes WHERE indexname IN \
                 ('file_accessibility_report_unique_idx', 'file_upload_accessibility_report_idx')"
            ),
            0
        );
        let refused = connection
            .batch_execute(&insert_report_sql(
                publication_id,
                "10.1234/abc/refused.html",
            ))
            .expect_err("the restored rules must refuse a report row");
        assert!(refused.to_string().contains("file_type_check"), "{refused}");

        // Up accepts the rows that are there, then report rows again.
        connection
            .run_pending_migrations(MIGRATIONS)
            .expect("Failed to reapply migrations on populated tables");
        assert_eq!(count(connection, "file"), 2);
        assert_eq!(
            count(
                connection,
                "pg_indexes WHERE indexname IN \
                 ('file_accessibility_report_unique_idx', 'file_upload_accessibility_report_idx')"
            ),
            2
        );
        connection
            .batch_execute(&insert_report_sql(
                publication_id,
                "10.1234/abc/def_pdf_accessibility-report.html",
            ))
            .expect("Failed to insert a report row after the reapply");
        let duplicate = connection
            .batch_execute(&insert_report_sql(
                publication_id,
                "10.1234/abc/second.html",
            ))
            .expect_err("a second report for one publication must be refused");
        assert!(
            duplicate
                .to_string()
                .contains("file_accessibility_report_unique_idx"),
            "{duplicate}"
        );
    }
}
