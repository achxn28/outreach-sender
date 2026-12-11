import { execFileSync } from "node:child_process";
import { createHash, randomUUID } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { resolve } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath, pathToFileURL } from "node:url";
import { parseArgs } from "node:util";
import { prepareBatch, wasContacted } from "./prepare-batch.mjs";

const normalize = value => value?.trim().toLowerCase() || "";
const emailPattern = /^[^\s@:/<>]+@[^\s@:/<>]+\.[^\s@:/<>]+$/;
const url = value => /^https?:\/\//i.test(value ?? "") ? value : "";
const notes = (...values) => values.filter(Boolean).join("\n");
const label = (name, value) => value ? name + ": " + value : "";

function mapLead(row, type) {
  const research = type === "Research";
  const email = normalize(row[research ? "Public university email" : "Public work email"]);
  return {
    type,
    status: "Saved",
    priority: row["Outreach priority"] === "Shortlist" ? "high" : "medium",
    organization_name: row[research ? "University" : "Company"],
    title: research ? row["Department or lab"] || "Faculty research" : row.Product || "Startup outreach",
    contact_name: row[research ? "Full name" : "Contact"],
    contact_email: emailPattern.test(email) ? email : "",
    website_url: url(row[research ? "Research or lab URL" : "Reference website"]),
    location: row[research ? "Location" : "Listed location"],
    technical_focus: research ? row["Research focus"] : row.Product,
    fit_notes: research ? label("High-school eligibility", row["High-school eligibility"]) : label("Size fit", row["Size fit"]),
    outreach_notes: research ? "" : row["Cold email project idea"],
    notes: notes(
      row["Contact notes"],
      label("Role", row[research ? "Appointment or role" : "Role"]),
      label("Contact source", url(row[research ? "Email source URL" : "Contact source"])),
      label("Eligibility source", url(row["Eligibility source URL"])),
      label("Contact profile", url(row["Named profile"])),
      label("Outreach route", row["Outreach route"]),
      !emailPattern.test(email) && label("Workbook email", email),
    ),
  };
}

function identity(lead) {
  return JSON.stringify([
    lead.type, normalize(lead.organization_name),
    normalize(lead.contact_name),
  ]);
}

function indexLeads(leads) {
  const emails = new Map();
  const identities = new Map();
  function add(lead) {
    const email = normalize(lead.contact_email);
    const key = identity(lead);
    if (email) emails.set(email, emails.has(email) ? null : lead);
    identities.set(key, identities.has(key) ? null : lead);
  }
  leads.forEach(add);
  return {
    add,
    hasEmail(email) { return emails.has(email); },
    match(lead) {
      const email = normalize(lead.contact_email);
      if (email && emails.has(email)) return emails.get(email);
      return identities.get(identity(lead));
    },
  };
}

function planImport(existing, leads) {
  const index = indexLeads(existing);
  const pending = [];
  const matched = new Set();
  const emailUpdates = new Map();
  let duplicates = 0;
  let ambiguous = 0;
  for (const lead of leads) {
    const match = index.match(lead);
    if (match === null) {
      ambiguous++;
      continue;
    }
    if (match) {
      if (match.id) {
        matched.add(match.id);
        if (!match.contact_email && lead.contact_email) {
          if (emailUpdates.has(match.id) && emailUpdates.get(match.id) !== lead.contact_email) emailUpdates.set(match.id, null);
          else if (!emailUpdates.has(match.id)) emailUpdates.set(match.id, lead.contact_email);
        }
      } else duplicates++;
      continue;
    }
    pending.push(lead);
    index.add(lead);
  }
  const newEmails = new Map();
  for (const email of emailUpdates.values()) newEmails.set(email, (newEmails.get(email) || 0) + 1);
  const updates = [...emailUpdates].filter(([, email]) => email && newEmails.get(email) === 1 && !index.hasEmail(email));
  ambiguous += emailUpdates.size - updates.length;
  return { pending, matched, duplicates, ambiguous, updates };
}

async function importWorkbook(values, tracker) {
  const fromTracker = name => import(pathToFileURL(resolve(tracker, "src/lib", name)).href);
  const [{ parseOpportunity }, { opportunityColumns }, { syncOutreachReceipts }] = await Promise.all([
    fromTracker("opportunity-model.ts"), fromTracker("opportunities.ts"), fromTracker("outreach-receipts.ts"),
  ]);
  const sheets = JSON.parse(execFileSync("python3", [fileURLToPath(new URL("read-outreach-workbook.py", import.meta.url)), values.file], { encoding: "utf8", maxBuffer: 8 * 1024 * 1024 }));
  const leads = Object.entries(sheets).flatMap(([sheet, rows]) => rows.map((row, i) => {
    const type = sheet === "Professors" ? "Research" : "Startup";
    if (type === "Research" && !row["Full name"]) throw new Error(sheet + " row " + (i + 2) + " is missing a name.");
    const parsed = parseOpportunity(mapLead(row, type));
    if (!parsed.data) throw new Error(sheet + " lead " + (i + 1) + " has invalid fields: " + Object.keys(parsed.errors).join(", "));
    return parsed.data;
  }));

  const backend = values.sqlite ? "sqlite" : process.env.TRACKER_DB_BACKEND || "sqlite";
  const columns = ["id", ...opportunityColumns, "created_at", "updated_at"];
  const timestamp = new Date().toISOString();
  const parameters = lead => [randomUUID(), ...opportunityColumns.map(key => lead[key]), timestamp, timestamp];
  let plan;
  let store;
  let close;
  let listHistory;
  let sync;
  try {
    if (backend === "postgres") {
      const { createTrackerPool, inTrackerTransaction, postgresTrackerStore } = await fromTracker("tracker-postgres.ts");
      const caFile = process.env.TRACKER_DATABASE_CA_FILE;
      const pool = createTrackerPool(process.env.TRACKER_DATABASE_URL ?? "", caFile && resolve(tracker, caFile));
      close = () => pool.end();
      store = postgresTrackerStore(pool);
      if (values.apply) {
        plan = await inTrackerTransaction(pool, async client => {
          await client.query("SET LOCAL lock_timeout = '5s'");
          await client.query("LOCK TABLE tracker.opportunities IN SHARE ROW EXCLUSIVE MODE");
          const { rows } = await client.query("SELECT * FROM tracker.opportunities");
          const result = planImport(rows, leads);
          const prefix = "INSERT INTO tracker.opportunities (" + columns.join(", ") + ") VALUES ";
          for (let start = 0; start < result.pending.length; start += 200) {
            const batch = result.pending.slice(start, start + 200);
            const tuples = batch.map((_, row) => "(" + columns.map((_, col) => "$" + (row * columns.length + col + 1)).join(", ") + ")");
            await client.query(prefix + tuples.join(", "), batch.flatMap(parameters));
          }
          for (const [id, email] of result.updates) {
            await client.query("UPDATE tracker.opportunities SET contact_email = $1, updated_at = $2 WHERE id = $3", [email, timestamp, id]);
          }
          return result;
        });
      } else {
        plan = planImport(await store.list(), leads);
      }
    } else if (backend === "sqlite") {
      const filename = values.sqlite ? resolve(values.sqlite) : resolve(tracker, process.env.OPPORTUNITY_DB_PATH || "data/opportunities.sqlite");
      const db = new DatabaseSync(filename, { readOnly: !values.apply });
      try {
        db.exec("PRAGMA busy_timeout = 5000");
        if (values.apply) db.exec("BEGIN IMMEDIATE");
        plan = planImport(db.prepare("SELECT * FROM opportunities").all(), leads);
        if (values.apply) {
          const statement = db.prepare("INSERT INTO opportunities (" + columns.join(", ") + ") VALUES (" + columns.map(() => "?").join(", ") + ")");
          for (const lead of plan.pending) statement.run(...parameters(lead));
          const update = db.prepare("UPDATE opportunities SET contact_email = ?, updated_at = ? WHERE id = ?");
          for (const [id, email] of plan.updates) update.run(email, timestamp, id);
          db.exec("COMMIT");
        }
      } finally {
        db.close();
      }
      // The Tracker's store performs any migrations when opened and is only
      // needed for receipt writes. Preview reads the existing DB directly.
      if (values.apply) {
        const { openOpportunityStore } = await fromTracker("opportunities.ts");
        store = openOpportunityStore(filename);
        close = () => store.close();
      }
      if (!values.apply) {
        listHistory = () => {
          const reader = new DatabaseSync(filename, { readOnly: true });
          try { return [reader.prepare("SELECT * FROM opportunities").all(), reader.prepare("SELECT * FROM activities").all()]; }
          finally { reader.close(); }
        };
      }
    } else {
      throw new Error("Unsupported Tracker database backend.");
    }
    if (values.apply) sync = await syncOutreachReceipts(store);
    const [opportunities, activities] = store ? await Promise.all([store.list(), store.allActivities()]) : listHistory();
    if (values.prepare) {
      const result = prepareBatch(leads, opportunities, activities, values.status, values.limit, values.background);
      console.log(JSON.stringify(result));
      return;
    }
    const lastSent = new Map();
    for (const activity of activities) {
      if (!["Initial email sent", "Follow-up email sent"].includes(activity.activity_type)) continue;
      const { opportunity_id: id, occurred_at: sentAt } = activity;
      if (!lastSent.has(id) || Date.parse(sentAt) > Date.parse(lastSent.get(id))) lastSent.set(id, sentAt);
    }
    const workbookIndex = indexLeads(leads);
    const contacted = opportunities.filter(item => item.type !== "Formal Internship" && workbookIndex.match(item) && (
      lastSent.has(item.id) || wasContacted(item)
    )).map(item => ({
      organization: item.organization_name, contact: item.contact_name, status: item.status,
      lastEmailSentAt: lastSent.get(item.id) ?? null,
    }));
    console.log(JSON.stringify({
      mode: values.apply ? "applied" : "preview", backend, workbookLeads: leads.length,
      [values.apply ? "imported" : "wouldImport"]: plan.pending.length,
      existingMatches: plan.matched.size, duplicateRows: plan.duplicates, ambiguousRows: plan.ambiguous,
      [values.apply ? "emailsFilled" : "wouldFillEmails"]: plan.updates.length,
      contacted, ...(sync && { receiptsImported: sync.imported, receiptsPending: sync.unmatched.length, receiptSyncFailed: sync.failed }),
    }, null, 2));
    if (sync?.failed) throw new Error("Workbook import complete. Tracker could not sync some Outreach Sender receipts.");
  } finally {
    await close?.();
  }
}

async function watchWorkbook(values, tracker) {
  const checkInterval = 15_000;
  let lastImportedHash;
  let lastError;
  console.error("Watching " + values.file + " every 15 seconds. Press Ctrl+C to stop.");
  for (;;) {
    try {
      const hash = createHash("sha256").update(readFileSync(values.file)).digest("hex");
      if (hash !== lastImportedHash) {
        await importWorkbook(values, tracker);
        lastImportedHash = hash;
      }
      lastError = undefined;
    } catch (error) {
      if (error.message !== lastError) console.error(error.message + " Retrying in 15 seconds.");
      lastError = error.message;
    }
    await delay(checkInterval);
  }
}

async function main() {
  const { values } = parseArgs({
    options: {
      file: { type: "string" },
      tracker: { type: "string" },
      sqlite: { type: "string" },
      apply: { type: "boolean" },
      watch: { type: "boolean" },
      prepare: { type: "boolean" },
      limit: { type: "string" },
    },
  });
  if (values.prepare) {
    if (values.apply || values.watch) throw new Error("Prepare batches separately from Tracker imports.");
    const request = JSON.parse(readFileSync(0, "utf8"));
    values.status = request.status;
    values.background = request.background;
    values.limit = Number(values.limit ?? 10);
    if (!Number.isInteger(values.limit) || values.limit < 1 || values.limit > 10) throw new Error("Use a batch size from 1 to 10.");
  }
  if (values.watch || values.prepare) values.file ??= resolve(homedir(), "Downloads", "Summer 2027 Outreach - Final.xlsx");
  if (!values.file) throw new Error("Usage: npm run tracker:import -- --file WORKBOOK [--apply] [--tracker PATH] [--sqlite PATH]");
  values.file = resolve(values.file);
  const tracker = resolve(values.tracker ?? fileURLToPath(new URL("../../Tracker-Project/", import.meta.url)));
  if (!values.sqlite) {
    for (const filename of [".env.local", ".env"]) {
      const path = resolve(tracker, filename);
      if (existsSync(path)) process.loadEnvFile(path);
    }
  }
  if (values.watch) await watchWorkbook(values, tracker);
  else await importWorkbook(values, tracker);
}

main().catch(error => {
  console.error(error.message);
  process.exitCode = 1;
});
