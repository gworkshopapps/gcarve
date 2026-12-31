"""Lists every UI string the app can translate: the literals inside `i18n::t("…")` / `crate::i18n::t("…")` calls and
the const tables translated with `i18n::tr` (marked with a `// i18n` comment on the const line) in gcarve-app and
gcarve-ui, writes them to gcarve-ui/lang/en.json (keys only), and reports what each pack still lacks.
Run from rust/: python3 -I tools/i18n_keys.py
"""
import json, re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
LIT = r'"((?:[^"\\]|\\.)*)"'
CALL = re.compile(r"i18n::t(?:\(" + LIT + r"\)|f\(" + LIT + r",)")
# a one-line table, or one opened by "[ // i18n" up to its closing "];" line (strings may hold ";")
TABLE = re.compile(r"^[ \t]*(?:pub(?:\(crate\))? )?(?:const|static) (?:[^\n]*\[ // i18n\n.*?^[ \t]*\];|[^\n]*// i18n$)", re.M | re.S)


def lit(x):
    """a Rust string literal's inside as its text (Rust writes \\u{2019}, JSON \\u2019)"""
    return json.loads('"' + re.sub(r"\\u\{([0-9a-fA-F]{1,4})\}", lambda m: "\\u" + m.group(1).zfill(4), x) + '"')


def keys():
    out = []
    for crate in ("gcarve-app", "gcarve-ui"):
        for p in sorted((ROOT / crate / "src").rglob("*.rs")):
            src = p.read_text()
            at = re.search(r"\n#\[cfg\((?:all\()?test[^\n]*\n(?:pub(?:\(crate\))? )?mod ", src)  # (a test-only line may stand anywhere)
            if at:
                src = src[:at.start()]
            found = [lit(m.group(1) or m.group(2)) for m in CALL.finditer(src)]
            for m in TABLE.finditer(src):
                # ENGINE_TEXT also holds single lowercase words (material classes inside the feed advice)
                every = "ENGINE_TEXT" in m.group(0)
                found += [lit(x) for x in re.findall(LIT, m.group(0)) if re.search(r"[a-z]", x) and (every or x[:1].isupper() or " " in x)]
            out += [k for k in found if k not in out]
    return out


def main():
    ks = keys()
    (ROOT / "gcarve-ui/lang/en.json").write_text(json.dumps({k: "" for k in ks}, ensure_ascii=False, indent=0) + "\n")
    print(f"{len(ks)} strings, {sum(len(k) for k in ks)} characters")
    for f in sorted((ROOT / "gcarve-ui/lang").glob("*.json")):
        if f.name == "en.json":
            continue
        d = json.loads(f.read_text())
        miss = [k for k in ks if not d.get(k)]
        extra = [k for k in d if k not in ks]
        print(f"{f.stem}: {len(ks) - len(miss)} translated, {len(miss)} missing, {len(extra)} unused")


if __name__ == "__main__":
    main()
