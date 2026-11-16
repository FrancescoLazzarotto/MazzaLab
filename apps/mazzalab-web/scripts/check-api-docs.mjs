// Checks that the API descriptions parse and agree with the server: the
// OpenAPI file lists every route of http.rs, every $ref resolves, and the
// WebSocket schema is valid JSON.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { parse } from "yaml";

const root = fileURLToPath(new URL("../../../", import.meta.url));
const read = (path) => readFileSync(root + path, "utf8");
const problems = [];

const api = parse(read("docs/protocols/openapi.yaml"));
if (!String(api.openapi).startsWith("3.1")) problems.push(`openapi is ${api.openapi}, expected 3.1.x`);

// Every route the server has is described.
const routes = [...read("apps/mazzalab-server/src/http.rs").matchAll(/\.route\(\s*"(\/[^"]*)"/g)].map((match) => match[1])
  // The placeholder page of a server without a UI is not API.
  .filter((route) => route !== "/");
for (const route of routes) if (!(route in api.paths)) problems.push(`${route} is a route of http.rs but not in openapi.yaml`);
for (const path of Object.keys(api.paths)) if (!routes.includes(path)) problems.push(`${path} is in openapi.yaml but not a route of http.rs`);

// Every $ref points at something.
const lookup = (document, ref) => ref.slice(2).split("/").reduce((node, key) => node?.[key], document);
const walk = (document, node, where) => {
  if (Array.isArray(node)) node.forEach((item, index) => walk(document, item, `${where}[${index}]`));
  else if (node && typeof node === "object") {
    if (typeof node.$ref === "string" && lookup(document, node.$ref) === undefined) problems.push(`${where}: ${node.$ref} does not exist`);
    for (const [key, value] of Object.entries(node)) walk(document, value, `${where}/${key}`);
  }
};
walk(api, api, "openapi.yaml");

let schema;
try {
  schema = JSON.parse(read("docs/protocols/websocket.schema.json"));
} catch (error) {
  problems.push(`websocket.schema.json: ${error.message}`);
}
if (schema) walk(schema, schema, "websocket.schema.json");

if (problems.length > 0) {
  console.error(problems.join("\n"));
  process.exit(1);
}
console.log(`API docs ok: ${routes.length} routes, ${Object.keys(api.components.schemas).length} schemas`);
