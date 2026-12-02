---
default: patch
---

# UI polish: the relationship diagram header no longer overlaps its title and groups its tools (scope | zoom | layout and view | export), dropping labels to icons when the window is narrow. The SQL editor's connection and database are full-size dropdowns, and the tab title leaves no empty slot when it shrinks away. The sidebar's `+` opens the new-connection form directly (right-click it to add a saved connection). Labels in the editor and diagram headers, the mode chip, the transaction controls and segmented controls now sit on one shared baseline, so CJK and Latin text no longer drift up to 2 px apart, and every control in those bars is 28 px high. Segmented controls that fill a row (the unlock duration, the connection environment, MCP access, the Git panel switch) split it into equal segments. In the Production unlock dialog the reason is optional and the connection name can be copied with one click.
