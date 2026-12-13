// Steps shared by the working-tree checks, axe runs and screenshots of the mock build.
import { click, enter, waitFor } from "../../tests/design/lib/helpers.mjs";

export const workingTreePath = "/demo/working-tree";
export const waitForDiffs = (ev) => waitFor(ev, () => !document.querySelector("#files [data-diff-loading]"), "open diffs to finish reading");

export async function openWorkingTree(ev, path = workingTreePath) {
  await click(ev, "#open-repository");
  await waitFor(ev, () => document.querySelector("#open-repository-dialog")?.open, "the Open dialog");
  await enter(ev, "#open-path", path);
  await waitFor(ev, () => !document.querySelector("#open-submit").disabled, `Open to validate ${path}`);
  await click(ev, "#open-submit");
  await waitFor(ev, (name) => document.querySelector('#repo-tabs [aria-selected="true"] strong')?.textContent === name
    && document.querySelector('#commit-trigger:not([hidden])') && document.querySelector("#file-0"), "the working tree and commit context", path.split("/").at(-1));
  await waitForDiffs(ev);
}