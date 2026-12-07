// Chrome refuses module scripts and crossorigin assets over file://. Post-process the mock build's
// index.html: module script -> classic deferred script, and drop crossorigin attributes.
import { readFileSync, writeFileSync } from "node:fs";

const file = process.argv[2];
if (!file) throw new Error("usage: node classic-html.mjs <index.html>");

const html = readFileSync(file, "utf8");
const out = html
  .replace(/<script\b[^>]*>/g, (tag) => tag
    .replace(/\stype="module"/, "")
    .replace(/\scrossorigin(="[^"]*")?/, "")
    .replace(/^<script/, "<script defer"))
  .replace(/<link\b[^>]*>/g, (tag) => tag.replace(/\scrossorigin(="[^"]*")?/, ""));
if (/type="module"/.test(out)) throw new Error("module script left in " + file);
writeFileSync(file, out);
