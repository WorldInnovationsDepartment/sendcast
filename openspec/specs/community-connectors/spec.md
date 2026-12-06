# community-connectors Specification

## Purpose
Lets a person publish to online communities from Sendcast: Reddit subreddits, Skool groups, MeWe timelines and groups, Whop forums, Moltbook and Dribbble.

## Requirements

### Requirement: Connect and publish to Reddit
The Reddit connector SHALL connect through a browser login with the person's own Reddit app and SHALL publish a text, link or image post with a required title to a subreddit, with optional flair and the NSFW and spoiler marks.

#### Scenario: Subreddit requires flair
- **WHEN** a target goes to a subreddit that requires flair and carries none
- **THEN** validation fails and lists the subreddit's flairs

#### Scenario: Choose flair
- **WHEN** the person opens the flair option for a chosen subreddit
- **THEN** that subreddit's flairs are listed to choose from

#### Scenario: Reddit refuses the post
- **WHEN** Reddit refuses the post with a subreddit rule message
- **THEN** the target fails with Reddit's message

### Requirement: Connect Skool with a session cookie
The Skool connector SHALL connect with the session cookie values the person copies from their signed-in browser, SHALL confirm them against Skool before saving, and SHALL show in the connection flow that this is not an official API and may put the account at risk.

#### Scenario: Cookie expired
- **WHEN** Skool refuses the stored cookie while publishing
- **THEN** the target fails with a credentials error and the account shows that it needs reconnecting with a fresh cookie

#### Scenario: Missing cookie value
- **WHEN** a person leaves out one of the required cookie values
- **THEN** connecting fails and names the missing value

### Requirement: Publish to a Skool group
The Skool connector SHALL publish a post with a title, text and images to a group and category chosen from those the account belongs to.

#### Scenario: Category closed to members
- **WHEN** Skool refuses the post because members cannot post in the category
- **THEN** the target fails with an invalid error that says so

### Requirement: Connect MeWe with the person's MeWe app
The MeWe connector SHALL connect through MeWe's browser login using the app id and API key MeWe issued to the person, and SHALL wait for the login to be approved on MeWe before saving.

#### Scenario: Login still pending
- **WHEN** the person returns before approving the login on MeWe
- **THEN** connecting does not fail; Sendcast says to approve it on MeWe and try again

### Requirement: Publish to MeWe
The MeWe connector SHALL publish a post with text and images to the person's timeline or to a group chosen from those they belong to.

#### Scenario: Group post
- **WHEN** a target chooses one of the person's groups
- **THEN** the post appears in that group and the target records the group's address

### Requirement: Connect and publish to Whop
The Whop connector SHALL connect through a browser login with the person's own Whop app, and SHALL publish a forum post with text and images to a forum chosen from the companies the account manages.

#### Scenario: Choose a forum
- **WHEN** the person opens the forum option
- **THEN** the forums of their companies are listed to choose from

### Requirement: Connect and publish to Moltbook
The Moltbook connector SHALL connect with an agent API key, SHALL confirm the agent is claimed and active before saving, and SHALL publish a post with a title and text of up to 300 characters to a chosen community.

#### Scenario: Agent not claimed
- **WHEN** Moltbook reports that the agent has not been claimed by its owner
- **THEN** connecting fails and says how to claim the agent

### Requirement: Connect and publish to Dribbble
The Dribbble connector SHALL connect through a browser login with the person's own Dribbble app and SHALL publish a shot with a required title, one image, a description and tags.

#### Scenario: No image
- **WHEN** a Dribbble target has no image
- **THEN** validation fails and says a shot needs one image

#### Scenario: Upload permission missing
- **WHEN** Dribbble refuses the upload because the app lacks upload permission
- **THEN** the target fails with an error that links to the guide's section on Dribbble's upload access
