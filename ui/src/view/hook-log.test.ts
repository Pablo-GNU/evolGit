import { describe, expect, it } from "vitest";
import eventsFixture from "../../../src-tauri/tests/fixtures/ipc/commit-events.json";
import { parseCommitEventDto } from "../ipc/guards";
import type { CommitEventDto } from "../ipc/types";
import { emptyLog, failedLog, liveText, logEvent, type HookLog } from "./hook-log";

const output = (text: string, seq = 0, stream: "stdout" | "stderr" = "stdout"): CommitEventDto => ({ event: "output", seq, stream, text });
const capped = (limitBytes: number): CommitEventDto => ({ event: "outputCapped", limitBytes });
const play = (events: CommitEventDto[]): HookLog => events.reduce(logEvent, emptyLog());

describe("streamed hook output", () => {
  it("is the chunks in the order they arrived, stdout and stderr together", () => {
    const log = play([output("running pre-commit\n"), output("lint: 2 problems\n", 1, "stderr"), output("neve", 2)]);
    expect(liveText(log)).toBe("running pre-commit\nlint: 2 problems\nneve");
  });
  it("ignores the events that are not output, and starts empty", () => {
    expect(liveText(emptyLog())).toBe("");
    const log = play([{ event: "waitingForLock", attempt: 1, max: 5, path: "/r/.git/index.lock" }, output("a")]);
    expect(liveText(log)).toBe("a");
  });
  it("replays the wire fixture's events: its output, then the cap notice once", () => {
    const events = Array.from(eventsFixture, parseCommitEventDto);
    expect(liveText(play(events))).toBe("running pre-commit\nlint: 2 problems\nneve\n… live output stopped after 40 bytes");
  });
});

describe("the cap on the stream", () => {
  it("stops adding output after the cap and says so once, on a line of its own", () => {
    const log = play([output("a\n"), capped(60), output("never shown\n", 1)]);
    expect(liveText(log)).toBe("a\n… live output stopped after 60 bytes");
    expect(log.text).toBe("a\n");
  });
  it("shows one coherent notice when the cap is reported twice (WSL): the first, and no repeat", () => {
    const log = play([output("a"), capped(60), capped(72), output("late")]);
    expect(liveText(log)).toBe("a\n… live output stopped after 60 bytes");
    expect(log.cappedAt).toBe(60);
  });
  it("does not add a blank line when the output already ends with a line break, or when there is none", () => {
    expect(liveText(play([output("a\n"), capped(5)]))).toBe("a\n… live output stopped after 5 bytes");
    expect(liveText(play([capped(5)]))).toBe("… live output stopped after 5 bytes");
  });
});

describe("the output of a commit that Git refused", () => {
  const tail = { stdout: "hook: file 9\n", stderr: "lint: 3 problems\n", truncated: false };
  it("keeps the streamed output, which has the true order, when nothing was cut", () => {
    const log = play([output("a\n"), output("b\n", 1, "stderr")]);
    expect(failedLog(log, { stdout: "a\n", stderr: "b\n", truncated: false })).toBe("a\nb\n");
  });
  it("falls back to the retained tail when nothing was streamed, saying when older output was dropped", () => {
    expect(failedLog(emptyLog(), tail)).toBe("hook: file 9\nlint: 3 problems\n");
    expect(failedLog(emptyLog(), { ...tail, truncated: true })).toBe("… earlier output was dropped\nhook: file 9\nlint: 3 problems\n");
    expect(failedLog(emptyLog(), { stdout: "", stderr: "", truncated: false })).toBe("");
  });
  it("after a cap shows the end of the output with the one notice, and never the streamed part twice", () => {
    const log = play([output("hook: file 1\n"), capped(60), capped(72)]);
    expect(failedLog(log, tail)).toBe("… showing the end of the output (live output stopped after 60 bytes)\nhook: file 9\nlint: 3 problems\n");
    expect(failedLog(log, { ...tail, truncated: true }).split("live output stopped").length).toBe(2);
  });
  it("after a cap with no retained tail keeps what was streamed and the notice", () => {
    const log = play([output("hook: file 1\n"), capped(60)]);
    expect(failedLog(log, { stdout: "", stderr: "", truncated: false })).toBe("hook: file 1\n… live output stopped after 60 bytes");
  });
});
