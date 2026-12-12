import type { CommitEventDto, OutputTailDto } from "../ipc/types";

// The log region of #commit-composer (#commit-hook-log) over the commit events: the output streamed while Git and its
// hooks run, in the order it arrived. The stream has a cap; once it is reached nothing more is added and the gap is
// reported once, whatever the number of outputCapped events (on WSL two can arrive).
export interface HookLog {
  text: string;
  // Set by the first outputCapped event: the bytes after which streaming stopped.
  cappedAt: number | undefined;
}

export const emptyLog = (): HookLog => ({ text: "", cappedAt: undefined });

export function logEvent(log: HookLog, event: CommitEventDto): HookLog {
  if (event.event === "outputCapped") return log.cappedAt === undefined ? { ...log, cappedAt: event.limitBytes } : log;
  if (event.event === "output" && log.cappedAt === undefined) return { ...log, text: log.text + event.text };
  return log;
}

const stopped = (bytes: number) => `… live output stopped after ${bytes} bytes`;
const onOwnLine = (text: string, line: string) => (text === "" || text.endsWith("\n") ? `${text}${line}` : `${text}\n${line}`);

// What the log shows while the commit runs, and after it ends without a retained tail (stopped, or committed).
export const liveText = (log: HookLog): string => (log.cappedAt === undefined ? log.text : onOwnLine(log.text, stopped(log.cappedAt)));

// What the log shows once Git refused the commit. The retained tail is the end of the output, stdout then stderr;
// the streamed text has the true order. Without a cap the streamed text is complete and wins; after a cap the tail
// replaces it (it holds the end, and showing both would repeat lines) under the one notice.
export function failedLog(log: HookLog, tail: OutputTailDto): string {
  const retained = [tail.stdout, tail.stderr].filter((part) => part !== "")
    .reduce((all, part) => (all === "" || all.endsWith("\n") ? all + part : `${all}\n${part}`), "");
  if (log.cappedAt !== undefined) {
    return retained ? `… showing the end of the output (live output stopped after ${log.cappedAt} bytes)\n${retained}` : liveText(log);
  }
  if (log.text !== "") return log.text;
  return tail.truncated && retained ? `… earlier output was dropped\n${retained}` : retained;
}
