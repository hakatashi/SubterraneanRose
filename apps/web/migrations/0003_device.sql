create table "deviceCode" ("id" text not null primary key, "deviceCode" text not null, "userCode" text not null, "userId" text, "expiresAt" date not null, "status" text not null, "lastPolledAt" date, "pollingInterval" integer, "clientId" text, "scope" text, "name" text);

create table "device" ("id" text not null primary key, "userId" text not null references "user" ("id") on delete cascade, "name" text not null, "tokenHash" text not null unique, "createdAt" date not null, "lastUsedAt" date);

create index "device_userId_idx" on "device" ("userId");

create unique index "deviceCode_deviceCode_uidx" on "deviceCode" ("deviceCode");

create unique index "deviceCode_userCode_uidx" on "deviceCode" ("userCode");
