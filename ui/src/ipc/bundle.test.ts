import { build } from "vite";
import { expect, it } from "vitest";

async function ipcBundle(mode: string, entry = "src/ipc/index.ts"): Promise<string> {
  const bundle = await build({
    mode,
    logLevel: "silent",
    build: {
      write: false,
      lib: { entry, formats: ["es"] },
    },
  });
  const outputs = Array.isArray(bundle) ? bundle : [bundle];
  return outputs.flatMap((output) => {
    if (!("output" in output)) throw new Error("Expected a Vite build output");
    return output.output.flatMap((file) => file.type === "chunk" ? [file.code] : []);
  }).join("\n");
}

it("includes real IPC but no mock stub in the default production bundle", async () => {
  const code = await ipcBundle("production");
  expect(code).toContain("open_repository");
  expect(code).not.toContain("/demo/main");
});

it("selects the mock stub in dev:mock mode", async () => {
  const code = await ipcBundle("mock");
  expect(code).toContain("/demo/main");
  expect(code).toContain("/demo/working-tree");
  expect(code).toContain("New working notes");
  expect(code).not.toContain("open_repository");
});

it("keeps mock scenarios and fixtures out of the whole production app bundle", async () => {
  const code = await ipcBundle("production", "src/main.ts");
  expect(code).toContain("open_repository");
  expect(code).not.toContain("/demo/");
  expect(code).not.toContain("portable drive");
  expect(code).not.toContain("docker-desktop");
  expect(code).not.toContain("mock-token");
  expect(code).not.toContain("Y2Fm6S50eHQ=");
  expect(code).not.toContain("mock-working-tree:");
  expect(code).not.toContain("New working notes");
  expect(code).not.toContain("unexpected Discard confirmation");
});
