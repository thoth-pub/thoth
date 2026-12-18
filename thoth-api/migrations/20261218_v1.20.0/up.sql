-- A new enum value cannot be used in the transaction that adds it, so the
-- constraints and indexes that name it are in the next migration.
ALTER TYPE file_type ADD VALUE IF NOT EXISTS 'accessibility_report';
