### Guide screenshots

- Changed: every screenshot in the user guide is taken again from the current app, and the
  Search and Rebase pages gain one each (#1481).
- Internal: `scripts/check-release-tag.py` warns when `frontend/src/` changed since the previous
  release but no guide screenshot did; `e2e/screenshots/capture.sh` also optimises the images with
  `oxipng` when `optipng` is missing (#1481).
