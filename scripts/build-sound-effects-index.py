"""Builds the index of sound effects Kadr ships with
(`crates/kadr-sounds/data/usc-effects.tsv`, decision record 0156).

The effects are the ones of the USC optical sound effects library, digitised by
Craig Smith and published under CC0 on the Internet Archive (the collection
`usc-sound-effect-archive`, about 180 items). Only text is read: the list of the
items, then the description of each item's files. No sound is downloaded.

The Archive is asked one thing at a time, with a pause between two questions,
and each answer is kept in the folder given: a run that was stopped goes on where
it was, and an index can be built again without asking anything.

Usage: python scripts/build-sound-effects-index.py <folder for the answers>
"""

import json
import pathlib
import re
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

COLLECTION = "usc-sound-effect-archive"
USER_AGENT = "Kadr/0.1.0 (open source video editor)"
INDEX_PATH = (
    pathlib.Path(__file__).resolve().parent.parent
    / "crates" / "kadr-sounds" / "data" / "usc-effects.tsv"
)
PAUSE_IN_SECONDS = 1.5
LONGEST_REST_IN_SECONDS = 600
SHORTEST_EFFECT_IN_SECONDS = 0.2
# As much as Kadr accepts to download for an effect (kadr-sounds, `download.rs`).
LARGEST_EFFECT_IN_BYTES = 15 * 1024 * 1024

HEADER = """\
# Sound effects of the USC optical sound effects library, digitised by Craig Smith,
# published under CC0 1.0 on the Internet Archive (collection usc-sound-effect-archive).
# Written by scripts/build-sound-effects-index.py: do not edit by hand.
# A line "@item<TAB>category" starts an item; each line after it is one effect:
# file name<TAB>readable name<TAB>seconds<TAB>bytes
"""


def fetch(url):
    """The JSON answer of `url`, resting as long as the server asks when it is busy."""
    rest = 60
    while True:
        request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
        try:
            with urllib.request.urlopen(request, timeout=60) as answer:
                return json.load(answer)
        except urllib.error.HTTPError as error:
            if error.code not in (429, 503) or rest > LONGEST_REST_IN_SECONDS:
                raise
            asked = error.headers.get("Retry-After", "")
            time.sleep(max(rest, int(asked) if asked.isdigit() else 0))
            rest *= 2


def cached(folder, name, url):
    """The answer kept as `name` in `folder`, asked from `url` the first time."""
    path = folder / f"{name}.json"
    if not path.exists():
        answer = fetch(url)
        path.write_text(json.dumps(answer), encoding="utf-8")
        time.sleep(PAUSE_IN_SECONDS)
    return json.loads(path.read_text(encoding="utf-8"))


def seconds_of(length):
    """A length written "112.56" or "01:26" (or "1:02:03"), in seconds."""
    total = 0.0
    for part in str(length).split(":"):
        total = total * 60 + float(part)
    return total


def readable_name(file_name):
    """A file's name as people read it: `Steady Applause` for
    `R02-04-Steady Applause.mp3`, `Horse trots in stable, movement` for
    `HORSE/ANMLHors_Horse trots in stable; movement_CS_USC.mp3`."""
    name = re.sub(r"\.mp3$", "", file_name.rsplit("/", 1)[-1], flags=re.IGNORECASE)
    name = re.sub(r"([_\s]+CH?S)?([_\s]+USC)+[_\s]*$", "", name, flags=re.IGNORECASE)
    # The library's own code: "ANMLHors_", "BOATMisc-CREAKS_", "LIQMisc-OIL WELL_".
    name = re.sub(r"^[A-Z]{3,6}[a-z]*(-[A-Z ]+)?_", "", name)
    # Its tape and track numbers: "R02-04-", "G05-16_", "G04-22a-".
    name = re.sub(r"^[A-Z]{1,3}\s?\d+[-\s._]\d+[A-Za-z]?[-\s._]+", "", name)
    name = re.sub(r"\s*;\s*", ", ", name.replace("_", " "))
    # Apostrophes, quotation marks and dashes lost when the files were named.
    name = re.sub(r"(?<=\w)\?(?=\w)", "'", name)
    name = re.sub(r"\?([^?]+)\?", r'"\1"', name)
    name = name.replace(" ? ", " - ").replace("s? ", "s' ").replace("?", "")
    name = re.sub(r"^\d\d-(?=[A-Z])", "", name)
    return re.sub(r"\s+", " ", name).strip(" -.,")


def category_of(title):
    """`Red Library: Crowds Applause` without the library's own name and
    numbers, `SSE Library: VEHICLES` in usual letters."""
    category = re.sub(r"^.*?(Library|TAPE)[:\s]*", "", title.replace("_", " "), flags=re.IGNORECASE)
    category = re.sub(r"^[\d.:\s]+", "", category).strip()
    return category.capitalize() if category.isupper() else re.sub(r"\s+", " ", category)


def main(folder):
    folder.mkdir(parents=True, exist_ok=True)
    query = urllib.parse.urlencode(
        [("q", f"collection:{COLLECTION}"), ("rows", "500"), ("output", "json")]
        + [("fl[]", field) for field in ("identifier", "title", "licenseurl", "mediatype")]
    )
    items = cached(folder, "items", f"https://archive.org/advancedsearch.php?{query}")
    lines, effect_count, left_out = [], 0, 0
    for item in sorted(items["response"]["docs"], key=lambda item: item["identifier"]):
        identifier = item["identifier"]
        # Each item's own licence decides: nothing but CC0 is listed.
        if "publicdomain/zero" not in item.get("licenseurl", "") or item.get("mediatype") != "audio":
            print(f"left out (licence or kind): {identifier}", file=sys.stderr)
            continue
        quoted = urllib.parse.quote(identifier)
        files = cached(folder, identifier, f"https://archive.org/metadata/{quoted}/files")["result"]
        rows = []
        for file in files:
            name = file.get("name", "")
            if not name.lower().endswith(".mp3") or "length" not in file or "size" not in file:
                continue
            seconds, size = seconds_of(file["length"]), int(file["size"])
            if seconds < SHORTEST_EFFECT_IN_SECONDS or size > LARGEST_EFFECT_IN_BYTES or "\t" in name:
                left_out += 1
                continue
            rows.append(f"{name}\t{readable_name(name)}\t{seconds:g}\t{size}")
        if rows:
            lines.append(f"@{identifier}\t{category_of(item['title'])}")
            lines.extend(sorted(rows))
            effect_count += len(rows)
    INDEX_PATH.parent.mkdir(parents=True, exist_ok=True)
    with open(INDEX_PATH, "w", encoding="utf-8", newline="\n") as index_file:
        index_file.write(HEADER + "\n".join(lines) + "\n")
    print(f"{effect_count} effects written to {INDEX_PATH}, {left_out} left out (too short or too large)")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(pathlib.Path(sys.argv[1]))
