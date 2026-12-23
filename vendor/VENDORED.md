# Vendored crates

- dsd-measure and dsd-signal: snapshot of the dsd-measure repository at commit 4d0a29804e3bfd27c179bdca0f045101fea987e7
  (committed state only; tests, test vectors and oracle files left out).
  Temporary until dsd-measure is published; refresh with vendor/update-dsd-measure.sh.

Local patches, applied again by the refresh script (vendor/patches/):

- dff-chunk-walk.patch: a DFF chunk that ends past the file or its parent chunk is an error; before, a crafted size
  made the reader loop forever. Tests: crates/core/tests/dff_chunks.rs. Delete it when dsd-measure has the fix.
