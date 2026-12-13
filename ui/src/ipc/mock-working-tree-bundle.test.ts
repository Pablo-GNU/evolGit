import { build } from "vite";
import { expect, it } from "vitest";

it.each(["mock", "production"])("ships the working-tree scenario only in the mock app (%s)", async (mode) => {
  const bundle = await build({ mode, logLevel: "silent", build: { write: false } });
  const outputs = Array.isArray(bundle) ? bundle : [bundle];
  const chunks = outputs.flatMap((output) => {
    if (!("output" in output)) throw new Error("Expected a Vite build output");
    return output.output.filter((file) => file.type === "chunk");
  });
  // Both clients are static imports. Check the emitted code, not the pre-tree-shaking module graph.
  const code = chunks.map((chunk) => chunk.code).join("\n");
  expect(code.includes("open_repository")).toBe(mode === "production");
  for (const marker of ["/demo/working-tree", "mock-working-tree:", "New working notes", "mock-unavailable-discard", "unexpected Discard confirmation"]) {
    expect(code.includes(marker), marker).toBe(mode === "mock");
  }
});
