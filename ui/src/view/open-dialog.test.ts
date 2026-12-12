import { expect, it } from "vitest";
import checkFixtures from "../../../src-tauri/tests/fixtures/ipc/location-check.json";
import recentFixtures from "../../../src-tauri/tests/fixtures/ipc/recent-repositories.json";
import repositoryFixture from "../../../src-tauri/tests/fixtures/ipc/repository-main.json";
import { parseLocationCheckDto, parseRecentRepositoryDto, parseRepositoryDto } from "../ipc/guards";
import type { EnvironmentEntryDto, LocationCheckDto, RecentRepositoryDto, RepositoryDto } from "../ipc/types";
import {
  environmentOptions, locatedPath, openedText, recentRows, validationView, type RecentSource,
} from "./open-dialog";

const recent = Array.from(recentFixtures, parseRecentRepositoryDto);
const open: RepositoryDto = parseRepositoryDto(repositoryFixture);

// Local calendar times, so the texts do not depend on the machine's time zone.
const at = (year: number, month: number, day: number, hour: number, minute: number) =>
  new Date(year, month - 1, day, hour, minute).getTime();

const distro = (name: string, enabled: boolean): EnvironmentEntryDto =>
  ({ name, kind: "wsl", state: "running", isDefault: false, enabled, toolOwned: false });
const host = (name: string): EnvironmentEntryDto =>
  ({ name, kind: "native", state: "running", isDefault: false, enabled: true, toolOwned: false });

const check = (state: LocationCheckDto["state"], extra: Partial<LocationCheckDto> = {}): LocationCheckDto => ({
  state, environment: { kind: "native" }, ...extra,
});
const path = (display: string) => ({ display, raw: btoa(display) });

const source = (extra: Partial<RecentSource> = {}): RecentSource => ({ recent, now: at(2025, 12, 11, 10, 0), ...extra });

it("lists the Recent repositories in the IPC's order with name, environment and path", () => {
  const rows = recentRows(source());
  expect(rows.map((row) => [row.name, row.environment, row.path])).toEqual([
    ["evolgit", "Linux", "/home/user/dev/evolgit"],
    ["parser", "WSL · Debian", "/home/user/work/parser"],
    ["notes", "Windows", "C:\\dev\\notes"],
  ]);
});

it("says when each repository was last opened, as the board's Recent list does", () => {
  const now = at(2025, 12, 11, 18, 30);
  expect(openedText(at(2025, 12, 11, 9, 8), now)).toBe("Today, 09:08");
  expect(openedText(at(2025, 12, 10, 16, 20), now)).toBe("Yesterday, 16:20");
  expect(openedText(at(2025, 6, 6, 14, 31), now)).toBe("Jun 6, 14:31");
  expect(openedText(at(2025, 12, 11, 0, 5), now)).toBe("Today, 00:05");
  expect(recentRows(source({ now }))[0]?.opened).toMatch(/^(Today|Yesterday), \d\d:\d\d$|^\w{3} \d{1,2}, \d\d:\d\d$/);
});

it("marks the open repository's row as the open tab and the other rows as closed", () => {
  const rows = recentRows(source({ open: [open] }));
  // The fixture repository is /repo/main; no Recent row is that path, so every row is closed.
  expect(rows.map((row) => row.state)).toEqual(["Closed", "Closed", "Closed"]);
  const mine: RecentRepositoryDto = { name: "main", environment: { kind: "native" }, path: path("/repo/main"), lastOpenedAt: at(2025, 12, 11, 9, 0) };
  expect(recentRows(source({ open: [open], recent: [mine] }))[0]?.state).toBe("Open tab");
  // Identity is the environment plus the path (D2): the same path in another environment is another repository.
  const other: RecentRepositoryDto = { ...mine, path: path("C:\\Repos\\Main"), environment: { kind: "native" } };
  const windows: RepositoryDto = { ...open, root: path("c:\\repos\\main") };
  expect(recentRows(source({ open: [windows], recent: [other] }))[0]?.state).toBe("Open tab");
  expect(recentRows(source({ open: [windows], recent: [{ ...mine, path: path("C:\\Repos\\Other") }] }))[0]?.state).toBe("Closed");
  const wsl: RecentRepositoryDto = { ...mine, path: path("/home/u/repo"), environment: { kind: "wsl", distro: "Debian" } };
  expect(recentRows(source({ open: [{ ...open, root: path("/home/u/repo"), environment: { kind: "wsl", distro: "Debian" } }], recent: [wsl] }))[0]?.state)
    .toBe("Open tab");
  expect(recentRows(source({ open: [{ ...open, root: path("/home/u/repo") }], recent: [wsl] }))[0]?.state).toBe("Closed");
});

it("marks a repository open in a background tab as the open tab too", () => {
  const mine: RecentRepositoryDto = { name: "main", environment: { kind: "native" }, path: path("/repo/main"), lastOpenedAt: at(2025, 12, 11, 9, 0) };
  const other: RecentRepositoryDto = { ...mine, name: "other", path: path("/repo/other") };
  const closed: RecentRepositoryDto = { ...mine, name: "closed", path: path("/repo/closed") };
  // Two tabs open, the second one shown: the tab the app does not show is open just the same (D2), so its row is
  // an open tab and not "Closed".
  const shown: RepositoryDto = { ...open, root: path("/repo/main") };
  const background: RepositoryDto = { ...open, id: "r2", root: path("/repo/other"), commonDir: path("/repo/other/.git") };
  const rows = recentRows(source({ open: [shown, background], recent: [mine, other, closed] }));
  expect(rows.map((row) => [row.name, row.state])).toEqual([
    ["main", "Open tab"], ["other", "Open tab"], ["closed", "Closed"],
  ]);
  // Reading again with the other tab shown changes nothing: what is open is the tabs, not the selection.
  expect(recentRows(source({ open: [background, shown], recent: [other] }))[0]?.state).toBe("Open tab");
  // A tab of another environment with the same path is another repository, and its row stays closed.
  const wsl: RecentRepositoryDto = { ...other, environment: { kind: "wsl", distro: "Debian" } };
  expect(recentRows(source({ open: [shown, background], recent: [wsl] }))[0]?.state).toBe("Closed");
  // The backend's own bytes are the identity and decide before the rendering: a path whose rendering is lossy
  // (a byte that does not decode) is still the repository the tab holds.
  const bytes = btoa("/repo/mai\u00ffn");
  expect(recentRows(source({
    open: [{ ...open, root: { display: "/repo/mai\ufffdn", raw: bytes } }],
    recent: [{ ...mine, path: { display: "/repo/main", raw: bytes } }],
  }))[0]?.state).toBe("Open tab");
});

it("disables a row whose distribution is not enabled, and offers the themed Settings link", () => {
  const rows = recentRows(source({ environments: [host("Windows"), distro("Debian", false), distro("Ubuntu-24.04", true)] }));
  expect(rows.map((row) => [row.name, row.state, row.disabled, row.enableLink])).toEqual([
    ["evolgit", "Closed", false, false],
    ["parser", "Distribution not enabled", true, true],
    ["notes", "Closed", false, false],
  ]);
  const enabled = recentRows(source({ environments: [host("Windows"), distro("debian", true)] }));
  expect([enabled[1]?.state, enabled[1]?.disabled]).toEqual(["Closed", false]);
  // Nothing is disabled while the environments are unknown: the check answers when the row is opened.
  const unknown = recentRows(source());
  expect(unknown.every((row) => !row.disabled)).toBe(true);
});

it("offers the host and every distribution as the environment, disabled ones marked", () => {
  const options = environmentOptions([host("Windows"), distro("Debian", true), distro("Ubuntu-24.04", false)]);
  expect(options.map((option) => [option.value, option.label, option.disabled, option.environment])).toEqual([
    ["native", "Windows", false, { kind: "native" }],
    ["Debian", "WSL · Debian", false, { kind: "wsl", distro: "Debian" }],
    ["Ubuntu-24.04", "WSL · Ubuntu-24.04 · Not enabled", true, { kind: "wsl", distro: "Ubuntu-24.04" }],
  ]);
  expect(environmentOptions(undefined)).toEqual([]);
});

it("names a distribution's own path the way the app reaches it", () => {
  expect(locatedPath(undefined, " /demo/main ")).toBe("/demo/main");
  expect(locatedPath({ kind: "native" }, "/demo/main")).toBe("/demo/main");
  expect(locatedPath({ kind: "wsl", distro: "Debian" }, "/home/u/repo")).toBe("\\\\wsl.localhost\\Debian\\home\\u\\repo");
  // A path that already names its environment is left as it is.
  expect(locatedPath({ kind: "wsl", distro: "Debian" }, "\\\\wsl.localhost\\Debian\\home\\u\\repo"))
    .toBe("\\\\wsl.localhost\\Debian\\home\\u\\repo");
  expect(locatedPath({ kind: "wsl", distro: "Debian" }, "C:\\dev\\notes")).toBe("C:\\dev\\notes");
  expect(locatedPath({ kind: "wsl", distro: "Debian" }, "//server/share")).toBe("//server/share");
});

it("asks for a repository while the path is empty or being checked", () => {
  expect(validationView({ typed: "" })).toEqual({
    items: [{ symbol: "info", message: "Choose a recent repository or enter a path." }], enabled: false, label: "Open",
  });
  expect(validationView({ typed: "  " }).items).toEqual(validationView({ typed: "" }).items);
  expect(validationView({ typed: "/demo/main", pending: true })).toEqual({ items: [], enabled: false, label: "Open" });
  expect(validationView({ typed: "/demo/main" })).toEqual({ items: [], enabled: false, label: "Open" });
});

it("says a refused path in the check's own words and opens nothing", () => {
  expect(validationView({ typed: "relative/path", failure: { message: "Invalid path" } })).toEqual({
    items: [{ symbol: "alert", message: "Invalid path" }], enabled: false, label: "Open",
  });
});

it("offers the board's Enable in Settings link for a refusal that only enabling a distribution fixes", () => {
  // The Open flow words the refused path itself (openErrorMessage): the board's #open-validation carries the link.
  expect(validationView({
    typed: "\\\\wsl.localhost\\Debian\\home\\u\\repo",
    failure: { message: "WSL · Debian is not enabled.", settings: true },
  })).toEqual({
    items: [{ symbol: "alert", message: "WSL · Debian is not enabled.", settings: true }], enabled: false, label: "Open",
  });
});

it("answers every state of the board's validation with its own words and button", () => {
  expect(validationView({ typed: "/repo/main", check: check("ready") }))
    .toEqual({ items: [{ symbol: "check", message: "Ready to open" }], enabled: true, label: "Open" });
  expect(validationView({ typed: "/repo/main", check: check("alreadyOpen", { repositoryId: "r1", root: path("/repo/main") }) }))
    .toEqual({ items: [{ symbol: "check", message: "Already open" }], enabled: true, label: "Go to tab" });
  expect(validationView({ typed: "/repo/topic", check: check("worktree", { root: path("/repo/main") }) })).toEqual({
    items: [{ symbol: "info", message: "Worktree of main · opens the repository with this worktree selected" }],
    enabled: true, label: "Open",
  });
  expect(validationView({ typed: "/repo/main/nested", check: check("subfolder", { root: path("/repo/main") }) })).toEqual({
    items: [{ symbol: "check", message: "Ready to open" }, { symbol: "info", message: "Repository root: /repo/main" }],
    enabled: true, label: "Open",
  });
  expect(validationView({ typed: "/tmp", check: check("notARepository") }))
    .toEqual({ items: [{ symbol: "alert", message: "Not a Git repository." }], enabled: false, label: "Open" });
  expect(validationView({ typed: "/gone", check: check("missingFolder") }))
    .toEqual({ items: [{ symbol: "alert", message: "Folder not found." }], enabled: false, label: "Open" });
  expect(validationView({ typed: "\\\\wsl.localhost\\Debian\\home\\u", check: check("distributionNotEnabled", { environment: { kind: "wsl", distro: "Debian" } }) }))
    .toEqual({
      items: [{ symbol: "alert", message: "WSL · Debian is not enabled.", settings: true }],
      enabled: false, label: "Open",
    });
});

it("names the owning Windows repository, not the linked checkout Git reports as root", () => {
  const linked = {
    ...check("worktree", { root: path("C:/Users/user/evolgit-t16/repo-wt") }),
    worktreeRepositoryRoot: path("C:/Users/user/evolgit-t16/repo"),
  };
  expect(validationView({ typed: "C:\\Users\\user\\evolgit-t16\\repo-wt", check: linked })).toEqual({
    items: [{ symbol: "info", message: "Worktree of repo · opens the repository with this worktree selected" }],
    enabled: true, label: "Open",
  });
});

it("keeps the board's slow-path note without changing the answer", () => {
  const slow = check("ready", { warnings: [{ code: "slow_windows_mount" }] });
  expect(validationView({ typed: "/mnt/c/src/repo", check: slow }).items).toEqual([
    { symbol: "check", message: "Ready to open" },
    { symbol: "alert", message: "Slow path · WSL access to mounted Windows drives can be slower." },
  ]);
  expect(validationView({ typed: "/mnt/c/tmp", check: check("notARepository", { warnings: [{ code: "slow_windows_mount" }] }) }))
    .toEqual({
      items: [
        { symbol: "alert", message: "Not a Git repository." },
        { symbol: "alert", message: "Slow path · WSL access to mounted Windows drives can be slower." },
      ],
      enabled: false, label: "Open",
    });
});

it("reads the fixture answers as the board's four openable states", () => {
  const states = checkFixtures.map((entry) => validationView({ typed: "/fixture", check: parseLocationCheckDto(entry) }));
  expect(states.map((view) => [view.label, view.enabled])).toEqual([
    ["Open", true], ["Go to tab", true], ["Open", true], ["Open", true], ["Open", true], ["Open", false], ["Open", false],
    ["Open", false], ["Open", true], ["Open", false],
  ]);
  expect(states[2]?.items[0]?.message).toBe("Worktree of topic · opens the repository with this worktree selected");
  expect(states[8]?.items[0]?.message).toBe("Worktree of repo · opens the repository with this worktree selected");
  expect(states[9]?.items[0]?.message).toBe("Not a Git repository.");
  expect(states[3]?.items[1]?.message).toBe("Repository root: /home/user/work/parser");
  // Open's check carries no URL, so it never answers Already cloned; the case is here so the switch stays total (T14).
  expect(states[4]?.items[0]?.message).toBe("Already cloned here");
  expect(states[6]?.items).toContainEqual({ symbol: "alert", message: "Slow path · WSL access to mounted Windows drives can be slower." });
});
