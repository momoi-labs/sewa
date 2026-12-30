ALTER TABLE passkeys ADD COLUMN revoked_at timestamptz;

DO $$
DECLARE
    previous_check text;
BEGIN
    SELECT pg_get_expr(conbin, conrelid) INTO STRICT previous_check
    FROM pg_constraint
    WHERE conrelid = 'events'::regclass AND conname = 'events_kind_check' AND contype = 'c';

    EXECUTE format(
        'ALTER TABLE events
             DROP CONSTRAINT events_kind_check,
             ADD CONSTRAINT events_kind_check CHECK ((%s) OR kind = %L)',
        previous_check, 'passkey.revoked'
    );
END;
$$;
