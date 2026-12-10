// Builds `kadr-mcp` and puts it where Tauri's bundler takes it from,
// `src-tauri/binaries/kadr-mcp-<target triple>[.exe]`, so that the installer ships
// it next to the app (decision record 0032). `npm run package` runs it before
// building the app, through `src-tauri/tauri.bundle.conf.json`.
//
// Tauri names the target and the profile in `TAURI_ENV_TARGET_TRIPLE` and
// `TAURI_ENV_DEBUG`; run by hand (`npm run build:kadr-mcp`), the script builds for
// this computer, in release.

import { execFileSync, spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

/** The program's name: cargo's binary, and the sidecar's in `bundle.externalBin`. */
export const SIDECAR_NAME = "kadr-mcp";

const DESKTOP_APP_FOLDER = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const REPOSITORY_ROOT = resolve(DESKTOP_APP_FOLDER, "..", "..");
const SIDECAR_FOLDER = join(DESKTOP_APP_FOLDER, "src-tauri", "binaries");
/** Cargo's JSON messages for the whole workspace go well past Node's 1 MiB default. */
const CARGO_OUTPUT_LIMIT_IN_BYTES = 256 * 1024 * 1024;

/**
 * The file name Tauri expects for the sidecar built for `targetTriple`: the
 * name, the triple, and `.exe` for Windows. The installer drops the triple.
 * @param {string} targetTriple
 * @returns {string}
 */
export function sidecarFileNameFor(targetTriple) {
  const extension = targetTriple.includes("windows") ? ".exe" : "";
  return `${SIDECAR_NAME}-${targetTriple}${extension}`;
}

/**
 * This computer's target triple, from the text `rustc -vV` prints.
 * @param {string} rustcVersionText
 * @returns {string}
 */
export function hostTripleFrom(rustcVersionText) {
  const hostLine = rustcVersionText
    .split(/\r?\n/)
    .find((line) => line.startsWith("host: "));
  if (hostLine === undefined) {
    throw new Error("`rustc -vV` did not name this computer's target triple");
  }
  return hostLine.slice("host: ".length).trim();
}

/**
 * Cargo's arguments to build `kadr-mcp` for `targetTriple`.
 * @param {{ targetTriple: string, hostTriple: string, isDebug: boolean }} build
 * @returns {string[]}
 */
export function cargoBuildArgumentsFor({ targetTriple, hostTriple, isDebug }) {
  const cargoArguments = [
    "build",
    "--package",
    SIDECAR_NAME,
    "--bin",
    SIDECAR_NAME,
    "--message-format=json-render-diagnostics",
  ];
  if (!isDebug) {
    cargoArguments.push("--release");
  }
  // Without `--target`, cargo builds into `target/<profile>`, shared with the
  // workspace build: name the target only when it is not this computer.
  if (targetTriple !== hostTriple) {
    cargoArguments.push("--target", targetTriple);
  }
  return cargoArguments;
}

/**
 * The path of the `kadr-mcp` program in cargo's JSON messages.
 * @param {string} cargoMessagesText
 * @returns {string}
 */
export function builtProgramPathFrom(cargoMessagesText) {
  let programPath;
  for (const line of cargoMessagesText.split(/\r?\n/)) {
    if (!line.startsWith("{")) {
      continue;
    }
    const message = JSON.parse(line);
    const isKadrMcpProgram =
      message.reason === "compiler-artifact" &&
      message.target?.name === SIDECAR_NAME &&
      message.target?.kind?.includes("bin") === true &&
      typeof message.executable === "string";
    if (isKadrMcpProgram) {
      programPath = message.executable;
    }
  }
  if (programPath === undefined) {
    throw new Error("cargo did not report building the kadr-mcp program");
  }
  return programPath;
}

function buildKadrMcpSidecar() {
  const hostTriple = hostTripleFrom(
    execFileSync("rustc", ["-vV"], { cwd: REPOSITORY_ROOT, encoding: "utf8" }),
  );
  const targetTriple = process.env.TAURI_ENV_TARGET_TRIPLE || hostTriple;
  const isDebug = process.env.TAURI_ENV_DEBUG === "true";
  console.log(
    `Building ${SIDECAR_NAME} (${isDebug ? "debug" : "release"}, ${targetTriple}) for the installer…`,
  );
  const build = spawnSync(
    "cargo",
    cargoBuildArgumentsFor({ targetTriple, hostTriple, isDebug }),
    {
      cwd: REPOSITORY_ROOT,
      encoding: "utf8",
      maxBuffer: CARGO_OUTPUT_LIMIT_IN_BYTES,
      stdio: ["ignore", "pipe", "inherit"],
    },
  );
  if (build.error !== undefined) {
    throw build.error;
  }
  if (build.status !== 0) {
    console.error(`Building ${SIDECAR_NAME} failed: the installer would not have it.`);
    process.exitCode = build.status ?? 1;
    return;
  }
  const programPath = builtProgramPathFrom(build.stdout);
  mkdirSync(SIDECAR_FOLDER, { recursive: true });
  const sidecarPath = join(SIDECAR_FOLDER, sidecarFileNameFor(targetTriple));
  copyFileSync(programPath, sidecarPath);
  console.log(`${SIDECAR_NAME} ready for the installer: ${sidecarPath}`);
}

const isRunAsScript =
  process.argv[1] !== undefined &&
  import.meta.url === pathToFileURL(resolve(process.argv[1])).href;
if (isRunAsScript) {
  buildKadrMcpSidecar();
}
