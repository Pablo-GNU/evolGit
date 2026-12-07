# Vendored axe-core

- Name: axe-core
- Version: 4.14.1
- License: MPL-2.0 (see [LICENSE](LICENSE)). The vendored `axe.min.js` is distributed unmodified; its license terms apply to that file only, not the EvolGit suite.
- Source: https://registry.npmjs.org/axe-core/-/axe-core-4.14.1.tgz
- npm integrity: `sha512-FHfa+lmNjQZfJz1q8wKqIDwC6DExcHt/pkjNQb09a3NPjCKg2rhu5qb2S4r76ASyFNNtuFooJpZe37OgudVGtQ==`
- `axe.min.js` SHA-256: `29348999450cdf2849a8e70b7912fc2da85a849da39c0d0d5394f51d4a9ed95c`

## Refresh

Run from the repository root in a POSIX shell. For a version bump, first get the new tarball URL and `dist.integrity` from the official npm registry record, and replace the pinned values below. The following commands reproduce the current pin: they use a newly created empty directory, verify the registry SHA-512 before extraction, and extract only the two named files.

```sh
set -eu
scratch="$(mktemp -d)"
url='https://registry.npmjs.org/axe-core/-/axe-core-4.14.1.tgz'
integrity='sha512-FHfa+lmNjQZfJz1q8wKqIDwC6DExcHt/pkjNQb09a3NPjCKg2rhu5qb2S4r76ASyFNNtuFooJpZe37OgudVGtQ=='
curl --fail --silent --show-error --location "$url" --output "$scratch/axe-core.tgz"
python3 -I - "$scratch/axe-core.tgz" "$integrity" <<'PY'
import base64, hashlib, hmac, pathlib, sys

archive, expected = sys.argv[1:]
actual = "sha512-" + base64.b64encode(hashlib.sha512(pathlib.Path(archive).read_bytes()).digest()).decode("ascii")
if not hmac.compare_digest(actual, expected):
    raise SystemExit("axe-core tarball integrity mismatch")
PY
tar -xzf "$scratch/axe-core.tgz" -C "$scratch" package/axe.min.js package/LICENSE
python3 -I - "$scratch/package/axe.min.js" <<'PY'
import hashlib, pathlib, sys
print(hashlib.sha256(pathlib.Path(sys.argv[1]).read_bytes()).hexdigest())
PY
cp "$scratch/package/axe.min.js" "$scratch/package/LICENSE" tests/design/vendor/axe-core/
```

For a new version, record the new version, URL, integrity and printed SHA-256 here, update the expected SHA-256 in `tests/design/specs/a11y-axe.spec.mjs`, then run `node tests/design/run.mjs --only a11y-axe`.
