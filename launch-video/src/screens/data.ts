// Sample instance: five accounts on the three real connectors, in two groups.
export const ACCOUNTS = [
  { id: "li", name: "Dan", connector: "LinkedIn", groups: "Personal" },
  { id: "x", name: "@dan", connector: "X", groups: "Personal" },
  { id: "site", name: "dan.dev", connector: "Site", groups: "Personal" },
  { id: "nsx", name: "Night Shift", connector: "X", groups: "Music" },
  { id: "nssite", name: "nightshift.band", connector: "Site", groups: "Music" },
] as const;

export type AccId = (typeof ACCOUNTS)[number]["id"];

export const GROUPS = [
  { name: "Personal", members: ["li", "x", "site"] as AccId[] },
  { name: "Music", members: ["nsx", "nssite"] as AccId[] },
];

// Connector summaries, verbatim from src/connectors/*.rs descriptors.
export const CONNECTORS = [
  { name: "LinkedIn", summary: "Posts text, images and video to your LinkedIn personal profile" },
  { name: "X", summary: "Posts text, threads, images and video to your X account" },
  { name: "Site", summary: "Publishes an article to a static site by committing it to the site's GitHub repository" },
];

export const SHARED_TEXT = "Sendcast 0.1 is out: schedule posts to LinkedIn, X and your own site from one small program on a Raspberry Pi.";
export const X_TEXT = "Shipped Sendcast 0.1. One Rust binary schedules my posts, and it idles at 5.7 MB of RAM on my Pi.";
