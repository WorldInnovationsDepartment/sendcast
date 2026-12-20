-- Sendcast schema, version 7 (dismissing a target from "Needs attention").

-- When the owner dismissed a failed, partial or needs-attention target from the first screen, for
-- example after fixing it on the platform. The target keeps its state and history; it is only left
-- out of the attention list. Any later change of state clears it, so a new problem shows again.
ALTER TABLE targets ADD COLUMN dismissed_at INTEGER;

CREATE TRIGGER targets_undismiss_on_state AFTER UPDATE OF state ON targets
WHEN NEW.state IS NOT OLD.state AND NEW.dismissed_at IS NOT NULL
BEGIN
  UPDATE targets SET dismissed_at = NULL WHERE id = NEW.id;
END;
