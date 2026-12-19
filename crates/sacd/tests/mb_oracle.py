# Runs pysacd (the oracle of the tests) with MusicBrainz answered from recorded responses.
# argv: the pysacd command line. Environment: DSDTB_PYSACD_SRC, MBREC (a folder of responses,
# one file per URL, the URL percent-encoded as a name).
import os
import sys

sys.path.insert(0, os.environ["DSDTB_PYSACD_SRC"])
from pysacd import musicbrainz as mb  # noqa: E402

REC = os.environ["MBREC"]


def fname(url):
    return "".join(
        chr(b) if (chr(b).isalnum() and b < 128) or chr(b) in "._-" else "%%%02X" % b
        for b in url.encode()
    )


def _get(url, contact, accept="application/json", retries=5, limit=0, deadline=0, redirect_hosts=None):
    p = os.path.join(REC, fname(url))
    if not os.path.exists(p):
        raise mb.MBError("not found: " + url)
    with open(p, "rb") as f:
        return f.read(), ""


mb._get = _get
from pysacd.__main__ import main  # noqa: E402

sys.exit(main(sys.argv[1:]))
