---
description: "Authorize runfob for one private GitHub repository with a dedicated GitHub App or an expiring fine-grained personal access token."
keywords: "GitHub access authentication repository secret PAT permission administration app installation key client ID credentials registration token"
---

# Connect GitHub

Start with a single private repository. Anyone who can influence a job can run code on the worker. Check who can edit workflows, push dependencies or trigger jobs before granting access.

You need permission to add a runner. For a shared organization queue, use the [runner group guide](./organization.md).

## Choose a credential

Give the credential **Administration → Read and write** for the selected repository. This is a powerful grant. Limit it to that one repository. GitHub lists the required permissions for [creating a just-in-time runner](https://docs.github.com/en/rest/actions/self-hosted-runners).

Add **Actions → Read-only** on the repository if you want GitHub to supply verified results and step timings in [run history](./history.md). A runner can take jobs without this extra access.

### GitHub App for repeated boots

1. In GitHub, open the repository owner’s **Settings → Developer settings → GitHub Apps**. [Register a new GitHub App](https://docs.github.com/en/apps/creating-github-apps/registering-a-github-app/registering-a-github-app) dedicated to this drive. Disable webhooks if the App only authenticates runfob.
2. Set the repository permissions above. Install the App on the owner account and select only the intended private repository.
3. Copy the App’s **client ID**. In the App settings, [generate a private key](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/managing-private-keys-for-github-apps). Keep the downloaded PEM file in a private location outside the project.
4. In local setup, enter the repository as `owner/repository`. Choose the App, give its client ID and select the downloaded RSA PEM file. Setup uses the App installation for that owner.

### Fine-grained token for a short trial

1. Open your GitHub **Settings → Developer settings → Personal access tokens → Fine-grained tokens**. [Generate a token](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/managing-your-personal-access-tokens) with a short expiration.
2. Choose the resource owner and **Only select repositories**. Select the private repository and set its permissions as above. If the owner requires approval, wait for it.
3. Enter `owner/repository` in setup. Paste the token only at the hidden credential prompt. A temporary runner registration token cannot authorize future boots.

## Check the target

Verify the owner and repository shown by setup before you [prepare the USB](./prepare.md). A read check can establish access to a repository. The first runner registration after boot tests write access.

When you stop using the drive, [revoke the credential](./credentials.md). Removing a runner from GitHub leaves the credential valid.
