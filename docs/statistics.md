# Statistics: how they're counted

The Statistics page (`/admin/stats`, rules ST1–ST7 in `spec.md`) shows Administrators how the
instance is used. Nothing on it names a user or a team.

## Activity

- A **user** is active in an hour when they view a signed-in page, or an app or script acts for
  them through the API. One row per user per hour, kept 25 months.
- A **team** is active in an hour when its space is modified: its goals, tasks and risks, its
  members, its settings. Copied from its history every 10 minutes, so it outlasts the team.
- **Team sizes** are snapshotted at the end of every UTC day and kept for good.

Days are counted in UTC, or in the viewer's time zone (Settings › Working calendar): activity is
kept by the hour, so a day starts on the hour in whole-hour zones, and within 30–45 minutes in
zones like India or Nepal.

## Growth accounting

Each period (a day, a Monday-to-Sunday week, or a calendar month) is compared with the one before:

| | Users | Teams |
|---|---|---|
| **Sign-ups** | signed up in the period | made in the period |
| **Retained** | active in this period and the one before | modified in both |
| **Resurrected** | active in this period, not the one before | modified in this one, not the one before |
| **Lapsed** | active in the one before, not this one | modified in the one before, not this one |
| **Churned** | reached 28 days without activity during the period | reached 28 days without a modification |

Sign-ups, retained and resurrected together are everyone active in the period; lapsed and churned
are drawn below the line. **Active users** and **Active teams** count those active in the 28 days to
the end of each period. **Changes to team size** counts teams with more members, or fewer, than at
the start of the period; teams made or ended in it count as neither. The latest week or month may
still be running: it's drawn lighter, and the
figures at the top compare it with the same days of the period before.
