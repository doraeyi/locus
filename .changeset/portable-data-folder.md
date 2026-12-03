---
default: minor
---

# The portable zip now keeps everything next to the program: it ships a `data` folder beside `locus.exe`, and while that folder exists Locus writes settings, connections, history, logs, the audit log and downloaded updates there instead of AppData (`LOCUS_DATA_DIR` still comes first). Create a `data` folder next to the single exe to make it portable too; the installer and Scoop are unchanged. Updating a portable copy leaves `data` untouched. If `data` cannot be written to, Locus uses AppData for that run and says so. Saved passwords stay in Windows Credential Manager on this computer and do not travel with the folder. Existing AppData data is not copied automatically; see docs/configuration.md.
