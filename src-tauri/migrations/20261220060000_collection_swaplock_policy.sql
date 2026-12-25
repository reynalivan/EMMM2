-- Add per-collection SwapLock auto-policy applied on collection activation.
ALTER TABLE collections
    ADD COLUMN swaplock_mode TEXT NOT NULL DEFAULT 'inherit'
    CHECK(swaplock_mode IN ('inherit', 'lock_gameplay', 'lock_all', 'unlocked'));
