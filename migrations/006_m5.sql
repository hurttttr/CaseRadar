CREATE INDEX IF NOT EXISTS csv_last ON quotes(fetched_at) WHERE source='csv';
CREATE INDEX IF NOT EXISTS automatic_expiry ON quotes(fetched_at) WHERE source='steamdt';
