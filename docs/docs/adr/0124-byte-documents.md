# 0124: Editing the bytes of a file

- Status: **Proposed**, 2027-01-02. Nothing of it is built. Package P4E-058 asks for the owner's review before it is. The part that only reads is built and does not depend on this.
- Date: 2027-01-02
- Builds on the rules for safe writes in [security](../architecture/security.md), [0078](./0078-extension-source-layout.md) (source layout of extensions).

## Context

[Hex Editor](../guides/hex-editor.md) shows a file as bytes, whatever its size, and writes nothing. The package asks for overwriting, inserting and deleting bytes, with undo.

A text document cannot do that. It is Unicode text, so bytes that are no text would be lost, and it is in memory as a whole. Its undo, its language servers, its line ends and its formatting all suppose text.

A wrong byte in a program, a disk image or a database can destroy it, and nobody sees it at once. So what is asked here is mostly about what happens before and while a file is written.

## Proposal

1. **A document of its own.** The file stays as it is on the disk. Edits are a list of pieces: a range of the file, or bytes that were typed or pasted. Reading, finding and comparing go through that list, so a changed file is looked at in the same way as an unchanged one. The list is in `ide-hex`, and knows no file.
2. **Undo and redo are of bytes.** One step is one thing that a person did. Digits typed one after the other are one step. There is no common undo with text documents.
3. **Limits.** A file of at most **1 GiB** can be edited, with at most **64 MiB** of new bytes and 10,000 steps. Larger files can only be looked at, and the tab says so. Saving writes the whole file anew, so the limit is what a person can wait for and what needs free space on the disk.
4. **Nothing can be changed until the person switches that tab to editing.** Typing over bytes by accident is the usual mistake.
5. **Each save is reviewed.** It lists the changes with their offset, the old and the new bytes, and how the size changes. For a program, library or archive it says that a checksum or a signature may not hold any more. Sorite repairs neither.
6. **A save never writes into the file.** The new one is written beside it, flushed, and put in its place at once, as text files are saved today. Permissions are kept. A link, a file that may not be written, a full disk or a failure leaves the old one as it was.
7. **A file that changed on the disk is not overwritten.** The edits belong to the version they were made on. The person may save them as another file, or give them up.
8. **Unsaved edits are asked about when a tab, a folder or Sorite is closed.** They are not in crash recovery at first, which keeps text, and the tab says so.
9. **Only a person edits.** There is no tool for agents, no command that takes bytes, and no patching of running programs or devices.

## Alternatives

| | Why not |
|---|---|
| A text document in an encoding that keeps every byte (Latin-1) | Everything that supposes text would act on it, and a file has to fit into memory twice |
| Writing single bytes into the file | Fast for a huge file, but a power cut in between leaves it half changed, and there is no old version to go back to |
| Only overwriting, never inserting | Simpler, and every offset stays. But the package asks for both, and the list of pieces is the same |
| A copy in local history before each save | Local history leaves out binary files and has limits on size. To be looked at again if the review is not enough |

## Consequences

- Saving a large file needs its size in free space, and takes as long as copying it.
- Writing needs one addition to the safe file writer: content that comes in parts instead of all at once. That part is shared with text files, so it gets their tests too.
- The same list can later serve other views of bytes, such as the one of a program's sections.

## Questions for the owner {#questions}

1. Is the contract accepted, and may the part that writes be built?
2. Is 1 GiB the right limit? Recommended: yes. 256 MiB would save faster at worst; no limit would make a save of a disk image take minutes and its size again in free space.
3. May the first version be without crash recovery of byte edits? Recommended: yes, as it says so. The store for recovery would need another form of record.
