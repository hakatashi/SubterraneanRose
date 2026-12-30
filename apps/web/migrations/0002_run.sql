-- The event logs and the details of the analysis are in R2, at runs/<userId>/<clientRunId>/.
create table "run" (
  -- Made by the server. This is the one for URLs.
  "id" text not null primary key,
  "userId" text not null references "user" ("id"),
  -- Made by the player's PC, so that sending a run again does not add another. Anyone can send an ID that
  -- somebody else already uses, so it is only unique per user and must not identify a run on its own.
  "clientRunId" text not null,
  -- pending, done or failed
  "status" text not null,
  -- Error code, if failed
  "error" text,
  -- JSON
  "summary" text,
  -- Version of the definitions that the last analysis used
  "analysisVersion" integer,
  "createdAt" date not null,
  "updatedAt" date not null
) without rowid;

create unique index "run_userId_clientRunId_idx" on "run" ("userId", "clientRunId");
