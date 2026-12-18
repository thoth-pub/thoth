-- PostgreSQL cannot drop an enum value. The next migration's down removes
-- every row and rule that uses 'accessibility_report'; the unused value stays.
SELECT 1;
