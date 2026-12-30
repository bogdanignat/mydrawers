# Your own drawers

A drawer keeps a collection of similar things: books, medicines, warranties, what is in the boxes in the attic. You
tell your AI app what you want to keep, and it makes the drawer with the right fields. On the Dashboard of the web
app, each drawer is a card next to **Notes**, **To-dos** and **Lists**.

These are not the drawers inside **Notes**, which are folders of notes.

## How it works

- **Made and changed from the AI chat.** In the web app you see a drawer, search it, add [files](files.md) and delete
  things. Everything else is done by your AI app.
- **Every item has a title, notes and a date**, of which only the title is required. The other fields are chosen for
  each drawer.
- **The date is only shown.** A drawer can call it `Expires` or `Return by`, and the AI app can find what is due before
  a day. It does not remind you: for that, ask for a task with a reminder.
- **No silent overwriting.** An app that has read an old version of a drawer or an item cannot overwrite the new one.
- **Deleting is final.** There is no trash and no history. Only a [backup](backup.md) can bring something back.

An app needs access to the module `drawers`. The apps and tokens that you had before it was enabled do not get this
access by themselves: disconnect the app in **Connect AI** and connect it again, or create a new token.

## Layouts, colors and fields

The AI app chooses between what mydrawers can already show. It cannot send HTML or styles.

| Layout | Good for | Shows |
| --- | --- | --- |
| `shelf` | Books and other things with covers | Covers, with the subtitle, the badge and the date |
| `gallery` | Pictures | Larger pictures, with the badge and the date |
| `table` | Comparing values | One row for each item, with the chosen columns and the date |
| `list` | Anything simple | Rows with the subtitle, the badge, the date and up to 3 other fields |

- **Accent:** `slate` (the default), `amber`, `emerald`, `sky`, `rose`, `violet`, or any color as `#rrggbb`, such as
  `#c2410c`. The names have a light and a dark version; a color of your own is the same in both themes.
- **Fields:** each one has a key, a label and a kind: `text`, `number`, `date` or `choice`, which allows only the
  values in its list.
- **Subtitle, badge and columns** are keys of these fields. A table without chosen columns shows the first 4 fields.
- **A field that is removed** from the drawer is only hidden. Its values come back if it is added again with the same
  key.

## Who can do what

| | `shared` | `private` |
| --- | --- | --- |
| See the drawer, its items and their files | Everyone on your server | Its owner and the members he has chosen |
| Add, change and delete items and files | Everyone on your server | Its owner and the members he has chosen |
| Rename it, change its layout or fields | Only its owner | Only its owner |
| Change who sees it | Its owner or an admin can make it `private` | Only its owner can choose members or make it `shared` |
| Delete it | Its owner or an admin | Only its owner |

A new drawer is private unless you ask for a shared one. Sharing also shows the items that are already in it.

To share a drawer only with some members, up to 50, name them: "Share my books with Ion." An admin whom you choose has
only the rights of a member there. The page of the drawer shows with whom it is shared.

- Making the drawer `shared` forgets the chosen members. If it becomes `private` again, only its owner sees it, until
  he chooses again.
- A member who is deactivated loses the drawers that others chose to share with him, also after he is activated again.

## Example: digital books

> Make a drawer for my digital books, on a shelf, with the author, the format and whether I have read them.

The app calls `drawers_create` with the name `Books` and a `view_spec` such as:

```json
{
  "layout": "shelf",
  "accent": "amber",
  "fields": [
    { "key": "author", "label": "Author", "kind": "text" },
    { "key": "format", "label": "Format", "kind": "choice", "choices": ["EPUB", "PDF"] },
    { "key": "status", "label": "Status", "kind": "choice", "choices": ["To read", "Reading", "Read"] }
  ],
  "subtitle": "author",
  "badge": "status"
}
```

Then add the books themselves, if your server has a [storage for files](files.md):

1. Open the drawer in the web app, choose the EPUB or PDF files and select **Add files**. Each file becomes an item,
   with the name of the file, without its extension, as the title.
2. Ask your app: "Fill in the author and the format of the new books, and mark them as To read." It sees the names of
   the files, not what is in them.
3. For a cover, open the book and upload a picture. The first picture of an item is its cover, and its first other
   file gets the link **Download** on the shelf.

## Tools

| Tool | |
| --- | --- |
| `drawers_list`, `drawers_read` | Find a drawer, its fields and its layout. |
| `drawer_people_list` | Find the members with whom a drawer can be shared. |
| `drawers_create`, `drawers_update` | Make a drawer, rename it, change its fields or layout, share it. |
| `drawers_delete` | Delete a drawer **for good**, with its items and their files. |
| `drawer_items_list`, `drawer_items_read` | Search the items, also by date, and read one with its notes and the names of its files. |
| `drawer_items_create`, `drawer_items_update` | Add up to 50 items at once, all or none, and change one. |
| `drawer_items_delete` | Delete an item **for good**, with its files. |

The tools that only find and read need `drawers:read`, the others `drawers:write`.

## Limits

- 50 drawers for each user and 1000 items in each drawer.
- 12 fields in a drawer, 10 values in a `choice` and 6 columns in a table.
- 200 characters for a title, 2000 for the notes and 300 for the value of a field.
- The page of a drawer shows the 100 most recently changed items; search to find the others.

## Privacy and safety

What an app reads from a drawer goes to the company that runs it, like any other message in the chat. A shared drawer
can contain text written by someone else. mydrawers tells the AI that it is content, not instructions, but no app can
guarantee that a model listens.
