-- Bytes that a user has stored per day, for the limit in worker/runs.ts. A log that arrives again does not count.
create table "upload" (
  "userId" text not null references "user" ("id") on delete cascade,
  -- YYYY-MM-DD in UTC
  "day" text not null,
  "bytes" integer not null,
  primary key ("userId", "day")
) without rowid;
