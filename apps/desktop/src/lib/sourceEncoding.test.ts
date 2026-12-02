// Guards the front end's text against mojibake: UTF-8 read as Windows-1252 and
// saved again, which turned the speed badge's "×" into two other characters in
// a merge. Every source file is read as it is on disk. The broken samples below
// are written with escapes, so this file passes its own check.

import { describe, expect, it } from "vitest";

const SOURCE_FILES = import.meta.glob<string>(["/src/**/*.{ts,svelte,css,html}"], {
  query: "?raw",
  import: "default",
  eager: true,
});

/**
 * "Â", "Ã" or "â" followed by a character that Windows-1252 shows for a UTF-8
 * continuation byte (0x80 to 0xBF): the first two bytes of a UTF-8 character
 * read one byte at a time, as "×", "é" or "—" become once mis-encoded. The
 * replacement character too: bytes that were not UTF-8 at all.
 */
const MOJIBAKE =
  /[ÂÃâ][\u0080-¿ŒœŠšŸŽžƒˆ˜–—‘-‚“-„†-•…‰‹›€™]|�/u;

/** The lines of `text` with mojibake, as `line number: line`. */
function linesWithMojibake(text: string): string[] {
  return text
    .split("\n")
    .flatMap((line, index) => (MOJIBAKE.test(line) ? [`${index + 1}: ${line.trim()}`] : []));
}

describe("source files", () => {
  it("are all read", () => {
    expect(Object.keys(SOURCE_FILES)).toContain("/src/lib/components/editor/TimelineClip.svelte");
  });

  it("have no mis-encoded characters", () => {
    const problems = Object.entries(SOURCE_FILES).flatMap(([path, text]) =>
      linesWithMojibake(text).map((line) => `${path}:${line}`),
    );
    expect(problems).toEqual([]);
  });

  it("recognise mojibake, but not accented French", () => {
    // "2×", "été", "déjà" and "a — b", each mis-encoded once.
    expect(linesWithMojibake("2Ã—")).toHaveLength(1);
    expect(linesWithMojibake("Ã©tÃ©")).toHaveLength(1);
    expect(linesWithMojibake("dÃ©jÃ ")).toHaveLength(1);
    expect(linesWithMojibake("a â€” b")).toHaveLength(1);
    expect(linesWithMojibake("2× · « Déjà vu » — l’été, à côté, bâton, À, Ça, …")).toEqual([]);
  });
});
