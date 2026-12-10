import { describe, expect, it } from "vitest";

import {
  builtProgramPathFrom,
  cargoBuildArgumentsFor,
  hostTripleFrom,
  sidecarFileNameFor,
} from "./prepare-kadr-mcp-sidecar.mjs";

describe("the kadr-mcp sidecar", () => {
  it("is named as Tauri's bundler expects", () => {
    expect(sidecarFileNameFor("x86_64-pc-windows-msvc")).toBe(
      "kadr-mcp-x86_64-pc-windows-msvc.exe",
    );
    expect(sidecarFileNameFor("aarch64-apple-darwin")).toBe("kadr-mcp-aarch64-apple-darwin");
    expect(sidecarFileNameFor("x86_64-unknown-linux-gnu")).toBe(
      "kadr-mcp-x86_64-unknown-linux-gnu",
    );
  });

  it("finds this computer's triple in rustc's version text", () => {
    const text = "rustc 1.100.0 (abc 2026-11-01)\r\nbinary: rustc\r\nhost: x86_64-pc-windows-msvc\r\nrelease: 1.100.0\r\n";
    expect(hostTripleFrom(text)).toBe("x86_64-pc-windows-msvc");
    expect(() => hostTripleFrom("rustc 1.100.0")).toThrow();
  });

  it("builds in release into the shared folder unless told otherwise", () => {
    const host = "x86_64-pc-windows-msvc";
    const release = cargoBuildArgumentsFor({ targetTriple: host, hostTriple: host, isDebug: false });
    expect(release).toContain("--release");
    expect(release).not.toContain("--target");

    const debug = cargoBuildArgumentsFor({ targetTriple: host, hostTriple: host, isDebug: true });
    expect(debug).not.toContain("--release");

    const other = cargoBuildArgumentsFor({
      targetTriple: "aarch64-pc-windows-msvc",
      hostTriple: host,
      isDebug: false,
    });
    expect(other.slice(-2)).toEqual(["--target", "aarch64-pc-windows-msvc"]);
  });

  it("takes the program's path from cargo's messages", () => {
    const messages = [
      JSON.stringify({
        reason: "compiler-artifact",
        target: { name: "kadr-tools", kind: ["lib"] },
        executable: null,
      }),
      "   Compiling kadr-mcp v0.1.0",
      JSON.stringify({
        reason: "compiler-artifact",
        target: { name: "kadr-mcp", kind: ["bin"] },
        executable: "C:\\build\\release\\kadr-mcp.exe",
      }),
      JSON.stringify({ reason: "build-finished", success: true }),
    ].join("\n");
    expect(builtProgramPathFrom(messages)).toBe("C:\\build\\release\\kadr-mcp.exe");
    expect(() => builtProgramPathFrom(JSON.stringify({ reason: "build-finished" }))).toThrow();
  });
});
