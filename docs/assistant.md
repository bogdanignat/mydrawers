# Use mydrawers with your AI app

You talk to your AI app; it reads and writes your notes, tasks, lists and drawers in mydrawers, and remembers short
facts about you and your group, a family or friends. You do not have to know the names of the tools or of the settings
behind it.

## 1. Connect the app

Open **Connect AI** in mydrawers. It has the address of your server and the steps for each app. Claude and
ChatGPT run in the cloud, so your server needs a public `https` address.

## 2. Choose what it may do

When the app connects, you choose for notes, for tasks and for drawers: no access, read only, or read and write.

- **Read only** for tasks is enough to be told what is new in your lists and what you have to do today. For the dates
  of your drawers, the app needs at least **Read only** for drawers.
- **Read and write** for tasks is needed to add and complete tasks, and to confirm what you were told about them.
  Without it, the app tells you the same things again at the next check. The same is true for drawers and their dates.
- **Read and write** for drawers is needed to make drawers and to add things to them. It also allows moving them to the
  trash, but not deleting them forever: only you can do that, in the web app. The exceptions are the
  [values over time](drawers.md#values-over-time), such as the odometer of a car, the
  [comments](drawers.md#comments) and the [texts of files](drawers.md#texts-of-files), which the app can delete forever.

To change this later, disconnect the app and connect it again. Do the same with an app that you connected before your
server had drawers: it does not get access to them by itself.

The memory is not chosen separately: every connected app can read and change your own memories and the shared ones of
the group. It reads some of them at the start of conversations, sees the names of the members, and saves new facts by
itself. [Memory](memory.md) explains what is shared, what is private and who sees it.

## 3. Set your time zone

Say this once, with your own city, so that reminders and "today" are right:

> My time zone is Europe/Bucharest, save it in mydrawers.

## 4. Ask

Use your own words. Some examples:

- **A shared shopping list:** "Make a shopping list with milk, bread and apples, and share it with the family."
  Everyone on your server sees a shared list and can change it.
- **A weekly schedule:** "Help me plan my week: gym on Monday and Thursday at 18:00 for an hour, piano on
  Wednesday at 17:00. Show me the plan first, then save it."
- **A reminder:** "Remind me on Friday at 9 to call the dentist."
- **Your day:** "What do I have to do today?"
- **A library:** "Make a drawer for my digital books, on a shelf, with the author and whether I have read them."
- **The boxes in the storage room:** "Make a shared drawer for the boxes in the storage room, with the shelf and what is
  in each one." Later: "Which box has the Christmas lights?"
- **Warranties:** "Make a table with our warranties: the shop, the price and when each one expires." Later: "Which
  warranties expire before June?" or "Remind us 30 days before each one expires."

[Your own drawers](drawers.md) explains the layouts and who sees what. Pictures, books and PDFs are added by you, in the
web app, or by an app that [can send files itself](files.md#files-from-an-ai-app), if your server has a
[storage for files](files.md). In ChatGPT, attach the file in the chat and say to which item it goes.

You can also check things off by hand in mydrawers. **To-dos** has your lists of tasks and **Lists** has your
checklists, such as shopping; a checklist with everything checked off moves to **Done**. In a shared list,
**Mine** shows only what is assigned to you. A day of a task that repeats is marked from your AI app.

## 5. Be told what is new

Reminders, lists that others share, tasks that they assign to you and the
[dates of items in drawers](drawers.md#reminders) that have a reminder wait in your **inbox**. mydrawers itself sends
nothing to your phone; your AI app does, after it reads the inbox.

### Claude: a scheduled check

In a conversation, ask for a check, review the details, and select **Schedule**:

> Every morning at 8, read my mydrawers inbox and today's agenda. Tell me what is new and what I have to do today,
> then confirm the inbox items you told me about.

- It needs a paid plan and runs at most once an hour, so a reminder can reach you later than its time.
- It runs in the cloud, also when your own computer is off.
- In the settings of the connector, tools set to **Always ask** can stop a scheduled task. Allow `inbox_read`,
  `agenda_read` and `inbox_acknowledge`.

### ChatGPT: when something is new

In a cloud chat on the web, with the plugin selected, ask:

> When mydrawers tells you that my inbox has something new, read it, tell me, and confirm it.

- Choose how ChatGPT notifies you in **Settings > Notifications**.
- It depends on your plan and on your workspace. If ChatGPT does not offer it, ask for a scheduled task with the
  text for Claude.
- In **Connect AI**, the app then has the note "is told about new inbox items".

## What leaves your server

When ChatGPT asks to be told, mydrawers sends a short signed message to the address that ChatGPT gave. It has only
the id of the item, its kind (a reminder, a shared list, an assigned task or a date in a drawer) and its time. Titles
and names are not in it.

To tell you more, the app reads the item from your server, with the access that you gave it. What an app reads
goes to the company that runs it, as with everything else in a chat.

## Stop it

- To stop only the messages, delete the scheduled task in your AI app, or tell the app to stop.
- To stop everything, open **Connect AI** and disconnect the app. It loses access at once, and mydrawers sends it
  nothing more.

## What mydrawers cannot promise

- When your AI app runs a check, and whether it notifies you, is decided by that app, not by mydrawers.
- While your server is stopped, nothing is sent and nothing can be read. After a new start it continues, but
  reminders of tasks older than a day, and those of drawers older than 14 days, are no longer announced.
- Do not rely on it for anything where a late or missed reminder is dangerous, such as important medicine.
