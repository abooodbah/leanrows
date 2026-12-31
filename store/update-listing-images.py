"""Replace the pictures on the app's Microsoft Store page.

Usage: python store/update-listing-images.py check|publish

Reads store/listing-images.json: the app icon, the wide artwork and the
screenshots with a caption for each listing language. `check` only reads the
Store and tests the files. `publish` makes a new submission from the published
one, changes nothing but the pictures, and sends it to certification.

Uses the Microsoft Store submission API with the TENANT_ID, CLIENT_ID,
CLIENT_SECRET and PRODUCT_ID environment variables. Standard library only.
"""

import io
import json
import os
import struct
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
import zipfile
from pathlib import Path

STORE = Path(__file__).resolve().parent
API = "https://manage.devcenter.microsoft.com/v1.0/my/applications/"
SIZES = {"Icon": (300, 300), "PromotionalArt16x9": (1920, 1080), "Screenshot": (1920, 1080)}


def request(method, url, body=None, headers=None):
    data = body if body is None or isinstance(body, bytes) else json.dumps(body).encode()
    call = urllib.request.Request(url, data=data, method=method, headers=headers or {})
    if data is None and method in ("POST", "PUT"):
        call.add_header("Content-Length", "0")
    try:
        with urllib.request.urlopen(call, timeout=180) as answer:
            text = answer.read()
    except urllib.error.HTTPError as error:
        # The address can hold an upload key, so it is not printed.
        raise SystemExit(f"{method} failed: {error.code} {error.read().decode(errors='replace')[:800]}")
    return json.loads(text) if text.strip().startswith(b"{") else None


def sign_in():
    secret = "".join(c for c in os.environ["CLIENT_SECRET"] if "!" <= c <= "~")
    form = urllib.parse.urlencode({
        "grant_type": "client_credentials",
        "client_id": os.environ["CLIENT_ID"],
        "client_secret": secret,
        "resource": "https://manage.devcenter.microsoft.com",
    }).encode()
    answer = request("POST", f"https://login.microsoftonline.com/{os.environ['TENANT_ID']}/oauth2/token", form)
    return {"Authorization": "Bearer " + answer["access_token"], "Content-Type": "application/json"}


def field(record, name):
    """The API has written both fileName and FileName; find either."""
    for key in record:
        if key.lower() == name.lower():
            return key
    return name[0].upper() + name[1:]


def wanted_pictures():
    plan = json.loads((STORE / "listing-images.json").read_text(encoding="utf-8"))
    pictures = [("Icon", plan["icon"], {}), ("PromotionalArt16x9", plan["wideArt"], {})]
    pictures += [("Screenshot", shot["file"], shot["captions"]) for shot in plan["screenshots"]]
    for kind, name, captions in pictures:
        head = (STORE / name).read_bytes()[:24]
        size = struct.unpack(">II", head[16:24])
        if head[:8] != b"\x89PNG\r\n\x1a\n" or size != SIZES[kind]:
            raise SystemExit(f"{name} must be a PNG of {SIZES[kind]}, it is {size}.")
        for language, caption in captions.items():
            if len(caption) > 200:
                raise SystemExit(f"The {language} caption of {name} is longer than 200 characters.")
    return pictures


def listings_of(submission):
    return submission[field(submission, "listings")]


def images_of(listing):
    base = listing[field(listing, "baseListing")]
    key = field(base, "images")
    base.setdefault(key, [])
    return base[key]


def show(submission):
    for language, listing in listings_of(submission).items():
        print(language)
        for image in images_of(listing):
            print("  ", " | ".join(str(image.get(field(image, k))) for k in ("imageType", "fileStatus", "description", "fileName")))


def main(mode):
    pictures = wanted_pictures()
    headers = sign_in()
    app = API + os.environ["PRODUCT_ID"]
    state = request("GET", app, headers=headers)
    pending = state.get(field(state, "pendingApplicationSubmission"))
    published = state.get(field(state, "lastPublishedApplicationSubmission"))
    if not published:
        raise SystemExit("The app has no published submission to start from.")
    current = request("GET", f"{app}/submissions/{published[field(published, 'id')]}", headers=headers)
    show(current)
    for language in listings_of(current):
        for kind, name, captions in pictures:
            if kind == "Screenshot" and not captions.get(language.lower()):
                raise SystemExit(f"{name} has no caption for the {language} listing.")
    print("Waiting submission:", "yes" if pending else "none")
    if mode != "publish":
        return
    if pending:
        raise SystemExit("Another submission is waiting in Partner Center. Finish or delete it first.")

    submission = request("POST", f"{app}/submissions", headers=headers)
    number = submission[field(submission, "id")]
    print("New submission", number)
    try:
        archive = io.BytesIO()
        with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as pack:
            for language, listing in listings_of(submission).items():
                images = images_of(listing)
                kinds = {kind for kind, _, _ in pictures}
                for image in images:
                    if image[field(image, "imageType")] in kinds:
                        image[field(image, "fileStatus")] = "PendingDelete"
                for kind, name, captions in pictures:
                    path = f"{language}/{kind}-{Path(name).name}"
                    pack.write(STORE / name, path)
                    images.append({
                        "FileName": path,
                        "FileStatus": "PendingUpload",
                        "Description": captions.get(language.lower()),
                        "ImageType": kind,
                    })
        upload = submission[field(submission, "fileUploadUrl")]
        request("PUT", upload.replace("+", "%2B"), archive.getvalue(),
                {"x-ms-blob-type": "BlockBlob", "Content-Type": "application/zip"})
        request("PUT", f"{app}/submissions/{number}", submission, headers)
    except BaseException:
        # Leave no half-made submission in Partner Center.
        request("DELETE", f"{app}/submissions/{number}", headers=headers)
        print("Removed the unfinished submission.")
        raise
    request("POST", f"{app}/submissions/{number}/commit", headers=headers)
    status = {}
    for _ in range(60):
        time.sleep(15)
        status = request("GET", f"{app}/submissions/{number}/status", headers=headers)
        if status[field(status, "status")] != "CommitStarted":
            break
    state = status.get(field(status, "status"))
    print("Status:", state)
    details = status.get(field(status, "statusDetails")) or {}
    for group in ("errors", "warnings"):
        for item in details.get(field(details, group)) or []:
            print(group, item)
    if state == "CommitStarted" or "Failed" in str(state):
        raise SystemExit(f"The Store has not accepted the submission ({state}).")


if __name__ == "__main__":
    if len(sys.argv) != 2 or sys.argv[1] not in ("check", "publish"):
        raise SystemExit(__doc__)
    main(sys.argv[1])
