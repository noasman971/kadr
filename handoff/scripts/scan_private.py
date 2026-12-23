"""Lists what a push would publish that should stay private: run it before every push.

Usage: python scan_private.py <checkout> [<range>]      (the range is origin/main..HEAD by default)

The repository is public. The words that are private themselves (an email address, a
name, a phone's serial number) are never written here: put them in the environment
variable KADR_PRIVATE_WORDS, separated by commas.
"""
import os
import re
import subprocess
import sys

checkout = sys.argv[1]
commits = sys.argv[2] if len(sys.argv) > 2 else "origin/main..HEAD"
private_words = [re.escape(word.strip()) for word in os.environ.get("KADR_PRIVATE_WORDS", "").split(",") if word.strip()]
if not private_words:
    print("KADR_PRIVATE_WORDS is not set: only the general patterns are looked for.")
pattern = re.compile(
    "|".join([r"C:.{1,2}Users.{1,2}\w+", r"/c/Users/\w+", r"BEGIN .*PRIVATE", r"\.keystore", r"storepass", r"keypass", r"[\w.+-]+@[\w-]+\.\w+"] + private_words),
    re.IGNORECASE,
)


def git(*arguments):
    return subprocess.run(["git", "-C", checkout, *arguments], capture_output=True).stdout.decode("utf-8", "replace")


seen, file = set(), None
for line in git("log", "-p", "--no-merges", commits).splitlines():
    if line.startswith("+++ "):
        file = line[6:]
    elif line.startswith("+") and pattern.search(line) and (file, line) not in seen:
        seen.add((file, line))
        print(file, "|", line[:220])
print("-- in the commit messages")
for line in git("log", "--format=%B", commits).splitlines():
    if pattern.search(line):
        print(line[:200])
print("-- authors")
print(set(git("log", "--format=%an <%ae> / %cn <%ce>", commits).splitlines()))
