# Your own drawers

A drawer keeps a collection of similar things: books, warranties, plants, what is in the boxes in the attic. You
tell your AI app what you want to keep, and it makes the drawer with the right fields. On the Dashboard of the web
app, each drawer is a card next to **Notes**, **To-dos** and **Lists**.

## How it works

- **Made and changed from the AI chat.** In the web app you see a drawer and its [folders](#folders), search it, add
  and delete [files](files.md) and [comments](#comments), see its [values over time](#values-over-time), move things to
  the [trash](#trash), restore them or delete them forever. Everything else is done by your AI app.
- **Every item has a title, notes and a date**, of which only the title is required. The other fields are chosen for
  each drawer.
- **The date can remind you.** A drawer can call it `Expires` or `Return by`. The AI app can find what is due before a
  day, and an item can have a [reminder](#reminders).
- **No silent overwriting.** An app that has read an old version of a drawer or an item cannot overwrite the new one.
- **Deleting starts in the trash.** An AI app can only move drawers and items there and restore them; see
  [Trash](#trash). The exceptions are empty [folders](#folders), [values over time](#values-over-time),
  [comments](#comments) and the [texts of files](#texts-of-files), which it can delete forever.
- **Changes of items can be undone.** Each one keeps what the item had before; see [History](#history-and-undo).

An app needs access to the module `drawers`. The apps and tokens that you had before it was enabled do not get this
access by themselves: disconnect the app in **Connect AI** and connect it again, or create a new token.

## What is one item

An item is a thing with its own page: a car, a book, a whole document. A document with many rows is still **one item**:

- short facts for comparing it with other items go in its **fields**;
- numbers with a date go in its [values over time](#values-over-time), which its page shows as a table;
- everything else goes in its **notes**, which are Markdown: a heading for each part, and a table for what is not a
  number with a date. Notes written as plain text keep their line breaks. HTML is shown as text.

Only a list of separate things, such as an inventory, becomes an item for each of them. If both ways could fit, the AI
app is told to show you the options before it saves anything. You can also say it yourself: "Put this service book in
one item, with the numbers as values over time."

## Layouts, colors and fields

The AI app chooses between what mydrawers can already show. It cannot send HTML or styles.

| Layout | Good for | Shows |
| --- | --- | --- |
| `shelf` | Books and other things with covers | Covers, with the subtitle, the badge and the date |
| `gallery` | Pictures | Larger pictures, with the badge and the date |
| `table` | Comparing items | One row for each item, with the chosen columns and the date |
| `list` | Anything simple | Rows with the subtitle, the badge, the date and up to 3 other fields |

- **Accent:** `slate` (the default), `amber`, `emerald`, `sky`, `rose`, `violet`, or any color as `#rrggbb`, such as
  `#c2410c`. The names have a light and a dark version; a color of your own is the same in both themes.
- **Fields:** each one has a key, a label and a kind: `text`, `number`, `date` or `choice`, which allows only the
  values in its list.
- **Units:** a `number` field can have a `unit` for all its values, such as `km`, or `unit_from`, the key of a `text` or
  `choice` field that has the unit of each one, such as its currency. It needs one of them for
  [totals](#search-and-totals).
- **Subtitle, badge and columns** are keys of these fields. A table without chosen columns shows the first 4 fields.
- **Order:** the last changed items come first. Ask your AI app for the newest first, by the date of the items or by a
  field of the kind `date`: "Show the newest documents first, by their date." It sets `newest_by`. Items without that
  date come last.
- **Charts:** at most 3 on the page of the drawer, above its items, set in `view_spec.charts`. Each one shows a
  [series](#values-over-time), `{ "series": "odometer" }`, or a field of the kind `number` by a date, which is a field of
  the kind `date` or `due_on`: `{ "field": "cost", "by": "service_date", "unit": "EUR" }`. Its `kind` is `"line"` (the
  default) or `"bar"`, whose bars start from zero. Values outside their limits are red. For only a part of the time,
  add `from`, `to` or both, as `YYYY-MM-DD`; both days are included:
  `{ "series": "odometer", "from": "2025-01-01", "to": "2025-12-31" }`. A chart has the newest 200 values of that time,
  from all the items, and is not shown while it has none. Ask your AI app "Show me the charts of my car" to see them in
  the chat, if the app supports it; the others get a summary and a link.
- **A field that is removed** from the drawer is only hidden. Its values come back if it is added again with the same
  key.

## Search and totals

Ask your AI app in your own words: "In which document is the serial number of the boiler?" or "How much did we spend on
the car last year, by category?"

- **In all your drawers:** it finds words in the title, notes and fields of the items and in the
  [texts of their files](#texts-of-files), in every drawer that you can see. It can also choose the items with a date
  between two days, and those with files that have no text yet.
- **In one drawer:** it can also filter by a [folder](#folders) (always including its subfolders) or by items that are
  not in any folder, by up to 10 fields, by an exact value or, for numbers and dates, between two limits, and by another
  date than that of the item.
- **Totals are exact.** The server adds up a `number` field over all the items that match, not only over those shown,
  and can group them by another field or by date. An answer has at most 100 groups.
- **Different units are never added up.** Each unit or currency has its own total, so the field needs `unit` or
  `unit_from`. The app is also told how many values were left out because they have no unit or are not plain numbers.

## Folders

Items inside a drawer can be grouped into nested folders, up to 8 levels deep: for example, receipts by year, or
documents by person or topic.

- **Belong to the drawer, not to one member.** Unlike the personal folders of **Notes**, everyone who sees a drawer sees
  its folders, can create, rename, move and delete them, and can move items between them.
- **Organized from the AI chat.** Ask your AI app to create, rename, move or delete folders, and to move items between
  them. In the web app, you see the folders, open them and upload files directly into the open one with **Add files**.
- **Search and charts cover the whole drawer.** Searching a drawer finds items in all its folders, and the charts on the
  drawer's main page include all items. In the AI chat, filtering by a folder always includes its subfolders so that
  [totals](#search-and-totals) are never partial.
- **Only an empty folder can be deleted**, and deleting a folder is final (there is no trash for folders). Items in the
  trash do not keep a folder from being deleted; if restored later, they return to the top level of the drawer.

## Who can do what

| | `shared` | `private` |
| --- | --- | --- |
| See the drawer, its folders, items and their files | Everyone on your server | Its owner and the members he has chosen |
| Add, change, move and link items, organize folders, move items to the trash, add and delete files, their texts and values | Everyone on your server | Its owner and the members he has chosen |
| Read and add comments | Everyone on your server | Its owner and the members he has chosen |
| See and bring back old versions of items | Everyone, with [a limit](#history-and-undo) | Its owner and, with the same limit, the members he has chosen |
| Delete a comment | Its author or the owner of the drawer | Its author, while he sees the drawer, or the owner |
| Rename it, change its layout or fields | Only its owner | Only its owner |
| Change who sees it | Its owner or an admin can make it `private` | Only its owner can choose members or make it `shared` |
| Move it to the trash | Its owner or an admin | Only its owner |
| See its trash, restore, delete forever | Only its owner | Only its owner |

A new drawer is private unless you ask for a shared one. Sharing also shows the items that are already in it.

To share a drawer only with some members, up to 50, name them: "Share my books with Ion." An admin whom you choose has
only the rights of a member there. The page of the drawer shows with whom it is shared.

- Making the drawer `shared` forgets the chosen members. If it becomes `private` again, only its owner sees it, until
  he chooses again.
- A member who is deactivated loses the drawers that others chose to share with him, also after he is activated again.

## Reminders

Ask for them in the chat: "Remind us 30 days before each warranty expires."

- An item with a date can have a reminder from 0 to 365 days before it; 0 is on the day itself. The AI app sets it with
  `remind_days_before` and can remove it.
- **Everyone who sees the drawer is told**, each in his own inbox, at 9:00 in his time zone, or in UTC until he
  sets one. mydrawers sends nothing to your phone: your AI app [tells you](assistant.md#5-be-told-what-is-new) after it
  reads the inbox.
- If that moment has already passed when you set the reminder, it comes at once, unless the date itself has passed too.
- If the server is stopped at that moment, the reminder still comes after a new start, for up to 14 days.
- With another date or number of days, the old reminder leaves the inbox and the new one comes at its own time. An item
  in the trash reminds nobody.

## Texts of files

The server does not read what is in your files. An AI app that has a document in the chat can save its text next to the
file, as Markdown, with its tables. Then you can search it and ask about it in any chat, without the file.

- The AI is told to save the whole text of each document that it adds. For files added in the web app, give the document
  to your AI app and ask it to save the text; it can also find the items with files that have none.
- The text is written by the AI, so it can have mistakes. For anything important, check the file.
- Whoever sees the item can read the text and change it, through an AI app. The web app finds items by it, but does not
  show it.
- It is in the SQLite database and in its [backups](backup.md), not in the [bucket with the files](files.md).
- **It has no history and no trash of its own.** A new text replaces the old one for good, and the text is deleted at
  once with its file, or with an item that is deleted forever.

## History and undo

Each change of the title, notes, fields, date or reminder of an item keeps the version before it. Ask your AI app: "What
did this item say before?" or "Undo what you have just changed." The web app does not show old versions.

- An app can change up to 50 items of a drawer at once, all or none, and undo it in the same way. Undoing is also a
  change, so it can be undone too.
- An item keeps its newest 30 old versions, and more from the last 7 days, up to 100 in all.
- **Old versions stay private when you share.** Each time it changes who can see the drawer, what was replaced until
  then can be seen only by its owner.
- Files and their texts, folders, comments, links and values over time are not in the history, and neither are the name,
  the layout and the fields of the drawer. Only a [backup](backup.md) has what they were before.

## Links between items

Two items that belong together can be linked, also from different drawers: "Link this invoice to the car."

- A link has no direction: your AI app sees it on both items. The web app does not show links.
- **You see only the links to items that you can see.** To add or remove one, you have to see both items.
- An item can have at most 50 links, counting also those to items in the trash or in drawers that you cannot see.
- While an item is in the trash, its links are hidden, and they come back with it. They are gone when it is deleted
  forever.

## Values over time

An item can also have numbers that change over time: the odometer and the fuel consumption of a car, a water meter, the
temperature of a room. Tell your AI app what to write down: "The car has 45,200 km today." Then ask for a chart in the
chat: "How many kilometers did I drive each month?"

- Each number is in a **series** of the drawer, which has a name and a unit, such as `Odometer` in `km`. Several items can
  have values in the same series.
- **The unit never changes and nothing is converted.** A value in another unit is refused.
- A value has a day, or a day with the hour and the minute, in your local time. It can also have a note and the limits
  between which it is considered normal.
- **The same series, item and time means the same value:** the new number replaces the old one. So an import that was
  interrupted can be sent again.
- In the web app, the page of an item has a table with a row for each series and a column for each time, the newest
  first. It shows the newest 12 times. If everything was measured at the same time, it is a simple list of the values.
- In that table, **Normal (newest)** has the limits of the newest value of each series, but `below` and `above` compare
  each value with its own limits.
- `*` marks a value with a note. The name of the series opens the page where you can read it.
- **Values over time**, on the page of the drawer, has a line chart and a table for each series, with its newest 500
  values.
- If an item has several values in a series, the name of the series on its page opens only the values of that item.
  **Show all items** brings back the others.
- On the chart, each item has its own line. If every item has only one value, such as one document for each year, a single
  line joins them all.
- With 2 to 6 items that have their own lines, each item has its own color, and a legend under the chart tells which is
  which. Values outside their limits stay red.
- A value outside its limits is a red point on the chart, and the tables say `below` or `above`. The limits themselves
  are normal.
- **Deleting a value is final**, also from the AI app: there is no trash for values. While an item is in the trash, its
  values are hidden, and they come back with it.
- A series disappears with its last value. Its key can get another unit after its values are deleted forever, also those
  of items in the trash.

## Comments

Whoever sees an item can leave comments on it, on its page or through an AI app: "Tell the others that this book is at
my place." The notes of an item describe it; a comment is what you want to say to the others.

- A comment is plain text, on one or more lines. It shows who wrote it, when, and through which AI app, if any.
- **A comment cannot be changed**, only deleted, by its author or by the owner of the drawer. An admin has no other
  rights here, and an author who no longer sees the drawer cannot delete what he wrote.
- **Deleting a comment is final**, also from the AI app: there is no trash for comments. While an item is in the trash,
  its comments are hidden, and they come back with it.
- Nobody is told about a new comment.
- The page of an item shows its newest 50 comments. Your AI app can read all of them.

## Trash

**Move drawer to trash** is on the page of a drawer, outside its folders, and **Move item to trash** on the page of an
item; both ask you to confirm. Your trash has only what is from **your own** drawers, whoever moved it there. Nobody
else sees it, not even an admin.

- Open it with **Trash of your drawers** on the Dashboard, or ask your AI app what is in it.
- **Restore** brings back an item with its files, or a drawer with its items. The items that were already in the trash
  stay there.
- **A restored drawer is private**, without the members you had chosen, so that it is not shared again by mistake.
- While a drawer is in the trash, its items cannot be restored or deleted one by one.
- **Delete forever** is only in the web app, and only for what is already in the trash. It also deletes the files, and
  only a [backup](backup.md) can bring them back.
- The trash is never emptied by itself, and what is in it still counts for the limits.

A single file does not go to the trash: **Delete file** on the page of an item is final.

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
   the files, and what is in them only if their [text](#texts-of-files) was saved.
3. For a cover, open the book and upload a picture. The first picture of an item is its cover, and its first other
   file gets the link **Download** on the shelf.

## Tools

| Tool | |
| --- | --- |
| `drawers_list`, `drawers_read` | Find a drawer, its fields and its layout. |
| `drawer_people_list` | Find the members with whom a drawer can be shared. |
| `drawers_create`, `drawers_update` | Make a drawer, rename it, change its fields or layout, share it. |
| `drawers_trash`, `drawers_restore` | Move a drawer to the trash, or bring back one of your own, as a private one. |
| `drawers_trash_list` | See what is in the trash of your own drawers. |
| `drawer_folders_list` | List all [folders](#folders) of a drawer, with their paths and counts. |
| `drawer_folders_create`, `drawer_folders_update` | Create, rename or move a folder inside a drawer. |
| `drawer_folders_delete` | Delete an empty folder **forever**: there is no trash for folders. |
| `drawer_items_list` | [Search the items](#search-and-totals) of one drawer or of all, also by folder, in the texts of their files, by dates and fields, with exact totals. |
| `drawer_items_read` | Read an item with its notes, its files and which of them have a text, its newest 10 comments and the items linked to it. |
| `drawer_items_create`, `drawer_items_update` | Add up to 50 items at once (optionally in a folder), all or none, and change one, also its [reminder](#reminders). |
| `drawer_items_move` | Move up to 100 items of a drawer to a folder or to its top level, all or none. |
| `drawer_items_batch_update` | Change up to 50 items of a drawer at once, all or none. |
| `drawer_items_history` | See the [old versions](#history-and-undo) of an item. |
| `drawer_items_revert` | Bring back old versions of up to 50 items of a drawer at once, all or none. |
| `drawer_items_link`, `drawer_items_unlink` | [Link two items](#links-between-items), also from different drawers, or remove the link. |
| `drawer_files_add` | Add a file [attached in a chat with ChatGPT](files.md#files-attached-in-chatgpt) to an item. |
| `drawer_files_upload_link` | Get a link with which the app can [add a file](files.md#files-from-an-ai-app) to an item. |
| `drawer_files_text_write` | Save the [text of a file](#texts-of-files) as Markdown, a long one in parts. It replaces the old text **forever**. |
| `drawer_files_text_read` | Read the saved text of a file, a long one in parts. |
| `drawer_items_trash`, `drawer_items_restore` | Move up to 100 items of a drawer to the trash at once, all or none, with their files, or bring back one from your own drawers. |
| `drawer_series_list`, `drawer_values_query` | See which numbers a drawer has over time, and read them, for example for a chart. |
| `drawer_charts_read` | Show the charts of a drawer in the chat, or a summary of them in apps that cannot draw them. |
| `drawer_values_save` | Save up to 200 values of an item at once, all or none. The ones that were already there are replaced. |
| `drawer_values_delete` | Delete values of an item **forever**: there is no trash for them. |
| `drawer_comments_list`, `drawer_comments_add` | Read all the comments of an item, and add one. |
| `drawer_comments_delete` | Delete a comment **forever**: there is no trash for them. |

No tool deletes a drawer or an item forever, only empty folders, values, comments and the texts of files. The tools that only find and read need
`drawers:read`, the others `drawers:write`.

## Limits

- 50 drawers for each user, 200 folders (up to 8 levels deep) and 1000 items in each drawer, with those in the trash.
- 500 series and 20,000 values in each drawer, with those of the items in the trash.
- 12 fields in a drawer, 10 values in a `choice` and 6 columns in a table.
- 200 characters for a title, 10,000 for the notes and 300 for the value of a field.
- 200 comments on an item, each with at most 4000 characters.
- 256 KB for the text of a file, and 64 MB for all the texts in the drawers of a user, with those in the trash.
- 50 links on an item.
- The page of a drawer shows 100 items at a time, in its [order](#layouts-colors-and-fields); **Older items** and **Newer items** move between pages.

## Privacy and safety

What an app reads from a drawer goes to the company that runs it, like any other message in the chat. A shared drawer
can contain text written by someone else, and so can the text of a document. mydrawers tells the AI that it is content, not instructions, but no app can
guarantee that a model listens.
