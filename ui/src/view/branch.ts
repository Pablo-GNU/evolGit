import type { BranchDto } from "../ipc/types";

export interface BranchSummary {
  headLabel: string;
  upstreamLabel?: string;
  aheadBehindLabel?: string;
  aheadBehindAccessibleLabel?: string;
  detached: boolean;
}

export function branchSummary(branch: BranchDto): BranchSummary {
  const { head, oid, upstream, aheadBehind } = branch;
  if (!("name" in head)) {
    if (head.kind === "unknown") return { headLabel: "Unknown HEAD", detached: false };
    return { headLabel: oid ? `Detached HEAD at ${oid.slice(0, 7)}` : "Detached HEAD", detached: true };
  }
  const summary: BranchSummary = {
    headLabel: head.name,
    detached: false,
    upstreamLabel: upstream ? `Upstream ${upstream}` : "No upstream",
  };
  if (aheadBehind) {
    summary.aheadBehindLabel = `↑${aheadBehind.ahead} ↓${aheadBehind.behind}`;
    summary.aheadBehindAccessibleLabel = `ahead ${aheadBehind.ahead}, behind ${aheadBehind.behind}`;
  }
  return summary;
}
