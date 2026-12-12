-- BVC authentication schema
-- Works on MySQL 8.0+ and MariaDB 10.5+. Run once in your SQL editor.

-- Accounts --------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS users (
  id             BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
  -- Login name. The _ci collation makes the UNIQUE index case-insensitive,
  -- so "Alice" and "alice" can't both register.
  username       VARCHAR(32)  CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci NOT NULL,
  -- Name shown in calls; defaults to the username in the app.
  display_name   VARCHAR(64)  CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci NOT NULL,
  -- Argon2id hash in PHC format ($argon2id$v=19$...), never the plain password.
  password_hash  VARCHAR(255) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
  is_disabled    TINYINT(1)   NOT NULL DEFAULT 0,
  created_at     DATETIME(3)  NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  updated_at     DATETIME(3)  NOT NULL DEFAULT CURRENT_TIMESTAMP(3) ON UPDATE CURRENT_TIMESTAMP(3),
  last_login_at  DATETIME(3)  NULL,
  PRIMARY KEY (id),
  UNIQUE KEY uq_users_username (username),
  CONSTRAINT chk_users_username_len CHECK (CHAR_LENGTH(username) BETWEEN 3 AND 32)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

-- Login sessions (one row per signed-in browser/device) ---------------------
CREATE TABLE IF NOT EXISTS user_sessions (
  id            BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
  user_id       BIGINT UNSIGNED NOT NULL,
  -- SHA-256 of the session token. The raw token lives only in the user's cookie,
  -- so a database leak doesn't hand out working sessions.
  token_hash    BINARY(32)    NOT NULL,
  created_at    DATETIME(3)   NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  last_seen_at  DATETIME(3)   NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  expires_at    DATETIME(3)   NOT NULL,
  revoked_at    DATETIME(3)   NULL,
  ip            VARBINARY(16) NULL,          -- IPv4/IPv6 as bytes (INET6_ATON format)
  user_agent    VARCHAR(255)  NULL,
  PRIMARY KEY (id),
  -- Every authenticated request looks a session up by token hash.
  UNIQUE KEY uq_sessions_token (token_hash),
  -- "Log out everywhere" / list my devices.
  KEY idx_sessions_user (user_id, expires_at),
  -- Periodic cleanup: DELETE ... WHERE expires_at < NOW().
  KEY idx_sessions_expires (expires_at),
  CONSTRAINT fk_sessions_user FOREIGN KEY (user_id)
    REFERENCES users (id) ON DELETE CASCADE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

-- Login attempts, for brute-force throttling ---------------------------------
CREATE TABLE IF NOT EXISTS login_attempts (
  id          BIGINT UNSIGNED NOT NULL AUTO_INCREMENT,
  username    VARCHAR(32)   CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci NOT NULL,
  ip          VARBINARY(16) NULL,
  success     TINYINT(1)    NOT NULL,
  created_at  DATETIME(3)   NOT NULL DEFAULT CURRENT_TIMESTAMP(3),
  PRIMARY KEY (id),
  -- "Failed attempts for this username in the last 15 minutes".
  KEY idx_attempts_user_time (username, created_at),
  -- "Failed attempts from this IP in the last 15 minutes".
  KEY idx_attempts_ip_time (ip, created_at),
  -- Cleanup of old rows.
  KEY idx_attempts_time (created_at)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;
