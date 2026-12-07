import { expect, it } from "vitest";
import { branchSummary } from "./branch";

const oid = "0123456789abcdef0123456789abcdef01234567";

it("summarises a named branch with upstream and accessible ahead/behind", () => {
  expect(branchSummary({ oid, head: { kind: "named", name: "topic" }, upstream: "origin/topic", aheadBehind: { ahead: 2, behind: 0 } }))
    .toEqual({
      headLabel: "topic", detached: false, upstreamLabel: "Upstream origin/topic",
      aheadBehindLabel: "↑2 ↓0", aheadBehindAccessibleLabel: "ahead 2, behind 0",
    });
});

it("says so when a named branch has no upstream", () => {
  const summary = branchSummary({ oid, head: { kind: "named", name: "solo" } });
  expect(summary.upstreamLabel).toBe("No upstream");
  expect(summary).not.toHaveProperty("aheadBehindLabel");
});

it("describes detached and unknown heads as text", () => {
  expect(branchSummary({ oid, head: { kind: "detached" } })).toEqual({ headLabel: "Detached HEAD at 0123456", detached: true });
  expect(branchSummary({ head: { kind: "detached" } }).headLabel).toBe("Detached HEAD");
  expect(branchSummary({ head: { kind: "unknown" } })).toEqual({ headLabel: "Unknown HEAD", detached: false });
});
