-- The event logs and the details of the analysis are in R2, at runs/<userId>/<id>/.
create table "run" (
  "userId" text not null references "user" ("id"),
  -- Made by the player's PC, so it is only unique per user.
  "id" text not null,
  -- pending, done or failed
  "status" text not null,
  -- Error code, if failed
  "error" text,
  -- JSON
  "summary" text,
  -- Version of the definitions that the last analysis used
  "analysisVersion" integer,
  "createdAt" date not null,
  "updatedAt" date not null,
  primary key ("userId", "id")
) without rowid;
