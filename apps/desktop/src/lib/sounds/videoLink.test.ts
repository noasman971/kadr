import { expect, it } from "vitest";

import { folderNameOf, holdsWebAddress, holdsYouTubeAddress, videoStepFraction } from "./videoLink";

it("tells a link from words", () => {
  for (const link of [
    "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
    "youtu.be/aqz-KE-bpKQ",
    "  www.youtube.com/shorts/aqz-KE-bpKQ ",
    "Regarde ça : https://youtu.be/aqz-KE-bpKQ?si=x",
    "m.youtube.com/watch?v=aqz-KE-bpKQ",
  ]) {
    expect(holdsWebAddress(link), link).toBe(true);
    expect(holdsYouTubeAddress(link), link).toBe(true);
  }
  for (const link of ["https://example.com/song", "vimeo.com/12345", "https://notyoutube.com/watch?v=1"]) {
    expect(holdsWebAddress(link), link).toBe(true);
    expect(holdsYouTubeAddress(link), link).toBe(false);
  }
  for (const words of ["", "lofi", "piano triste", "Dr. Dre", "80s / 90s", "youtube", "a.b", "http"]) {
    expect(holdsWebAddress(words), words).toBe(false);
  }
});

it("tells how much of a step is done", () => {
  expect(videoStepFraction({ type: "readingLink" })).toBeNull();
  expect(videoStepFraction({ type: "downloading", receivedBytes: 25, totalBytes: 100 })).toBe(0.25);
  expect(videoStepFraction({ type: "downloading", receivedBytes: 25, totalBytes: null })).toBeNull();
  expect(videoStepFraction({ type: "converting", fraction: 0.5 })).toBe(0.5);
});

it("names the folder of a file", () => {
  expect(folderNameOf("D:\\Films\\Trip - Sounds\\Song.mp3")).toBe("Trip - Sounds");
  expect(folderNameOf("/home/me/Trip - Sounds/Song.mp3")).toBe("Trip - Sounds");
});
