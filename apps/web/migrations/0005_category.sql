-- From the analysis. Filled in when a run is analyzed by version 2 or later.
-- null also if the category is not known.
alter table "run" add column "category" text;
-- Like in the event log: full, continued, practice and so on.
alter table "run" add column "kind" text;
-- When the run began, in UTC, like the other dates. null if it is not known.
alter table "run" add column "startedAt" date;

-- Has everything that the list of categories needs, in the order in which the runs of a category are listed.
create index "run_userId_category_idx" on "run" ("userId", "category", ifnull("startedAt", ''), "id", "kind");

-- What a user wants to achieve in a category. Clearing the game is always there, so it has no row.
create table "challenge" (
  "userId" text not null references "user" ("id"),
  "category" text not null,
  -- The conditions in alphabetical order, joined with "+", such as clear+no_bomb+no_miss
  "goal" text not null,
  -- 1 if the pages show this one. At most one per category, and clearing the game if there is none.
  "selected" integer not null default 0,
  "createdAt" date not null,
  primary key ("userId", "category", "goal")
) without rowid;
