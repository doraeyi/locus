---
default: minor
---

# Three Windows downloads: the installer and a new portable zip ship `sidecar.exe` next to `locus.exe` instead of embedding it, so nothing is unpacked at run time (an exe that unpacks and starts another one trips some antivirus tools); the single-file `locus-<version>-windows-x64.exe` still embeds it. "Restart and update" keeps each copy the kind it is: an installed copy runs the new setup, a zip copy replaces `locus.exe` and `sidecar.exe` from the new signed zip (all or nothing), and the single exe replaces itself. `LOCUS_SIDECAR` set to something that is not a file is now an error instead of being skipped.
