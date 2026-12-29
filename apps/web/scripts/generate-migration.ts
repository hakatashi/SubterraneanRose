// Print the SQL that brings the database after all current migrations up to what Better Auth expects.
// Usage: node scripts/generate-migration.ts > migrations/<number>_<name>.sql
import { getMigrations } from "better-auth/db/migration";
import { authOptions } from "../worker/auth.ts";
import { migratedDatabase, testEnv } from "../test/support.ts";

const { compileMigrations } = await getMigrations(authOptions(testEnv(migratedDatabase())));
console.log(await compileMigrations());
