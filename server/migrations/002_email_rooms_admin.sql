-- Email logins, admin approval, password resets and rooms.
-- Works on MySQL 8.0+ and MariaDB 10.5+. Run once, after 001_auth.sql.

-- Accounts --------------------------------------------------------------------
-- `username` is no longer used to log in. Old accounts keep theirs so you can recognise
-- them; new accounts have none.
ALTER TABLE users
  MODIFY COLUMN username VARCHAR(32) CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci NULL,
  -- NULL only for accounts made before this migration, until an admin sets it.
  ADD COLUMN email       VARCHAR(254) CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci NULL AFTER id,
  ADD COLUMN is_admin    TINYINT(1)  NOT NULL DEFAULT 0 AFTER is_disabled,
  -- NULL = waiting for an admin.
  ADD COLUMN approved_at DATETIME(3) NULL AFTER is_admin,
  ADD UNIQUE KEY uq_users_email (email);

-- Accounts that already exist were in use before approval existed, so they stay usable.
UPDATE users SET approved_at = created_at WHERE approved_at IS NULL;

-- Login throttling now counts per email.
ALTER TABLE login_attempts
  CHANGE COLUMN username email VARCHAR(254) CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci NOT NULL;

-- Password reset links --------------------------------------------------------
CREATE TABLE IF NOT EXISTS password_resets (
  id          BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
  user_id     BIGINT UNSIGNED NOT NULL,
  -- SHA-256 of the token in the emailed link.
  token_hash  BINARY(32)      NOT NULL,
  created_at  DATETIME(3)     NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  expires_at  DATETIME(3)     NOT NULL,
  PRIMARY KEY (id),
  UNIQUE KEY uq_resets_token (token_hash),
  -- "How many links did this user ask for in the last hour".
  KEY idx_resets_user_time (user_id, created_at),
  -- Cleanup of old rows.
  KEY idx_resets_time (created_at),
  CONSTRAINT fk_resets_user FOREIGN KEY (user_id)
    REFERENCES users (id) ON DELETE CASCADE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

-- Rooms -----------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS rooms (
  id          BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
  name        VARCHAR(64) CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci NOT NULL,
  created_at  DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  PRIMARY KEY (id),
  UNIQUE KEY uq_rooms_name (name)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

-- Who can see and join a room. Admins can always do both and need no row here.
CREATE TABLE IF NOT EXISTS room_members (
  room_id   BIGINT UNSIGNED NOT NULL,
  user_id   BIGINT UNSIGNED NOT NULL,
  added_at  DATETIME(3)     NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  PRIMARY KEY (room_id, user_id),
  -- "Rooms this user can see".
  KEY idx_members_user (user_id),
  CONSTRAINT fk_members_room FOREIGN KEY (room_id)
    REFERENCES rooms (id) ON DELETE CASCADE,
  CONSTRAINT fk_members_user FOREIGN KEY (user_id)
    REFERENCES users (id) ON DELETE CASCADE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;
