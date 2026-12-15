CREATE TABLE IF NOT EXISTS observation (
  id INTEGER PRIMARY KEY, fingerprint TEXT UNIQUE NOT NULL,
  scope TEXT NOT NULL, topic TEXT NOT NULL, value TEXT NOT NULL, prior TEXT NOT NULL,
  session TEXT NOT NULL, host TEXT NOT NULL, signal TEXT NOT NULL, strength TEXT NOT NULL,
  at REAL NOT NULL, origin TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS topic_events ON observation(scope,topic,at);
CREATE TABLE IF NOT EXISTS rule (
  scope TEXT, topic TEXT, value TEXT, basis TEXT NOT NULL,
  at REAL, receipt INTEGER, PRIMARY KEY (scope,topic)
);
CREATE TABLE IF NOT EXISTS change (
  id INTEGER PRIMARY KEY, scope TEXT, topic TEXT, old TEXT, old_basis TEXT,
  value TEXT, basis TEXT, at REAL, evidence INTEGER, reason TEXT
);
CREATE TABLE IF NOT EXISTS tally (
  scope TEXT, topic TEXT, outcome TEXT, n INTEGER NOT NULL,
  PRIMARY KEY (scope,topic,outcome)
);
CREATE TABLE IF NOT EXISTS pending (
  session TEXT PRIMARY KEY, scope TEXT, choices TEXT, at REAL
);
CREATE TABLE IF NOT EXISTS suggestion (
  session TEXT PRIMARY KEY, scope TEXT, choices TEXT, at REAL
);
CREATE TABLE IF NOT EXISTS projection (
  scope TEXT PRIMARY KEY, directory TEXT, digest TEXT, exclusion INTEGER
);
CREATE TABLE IF NOT EXISTS setting (
  name TEXT PRIMARY KEY, value TEXT NOT NULL
);
