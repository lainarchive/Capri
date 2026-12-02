# Capri PR review

`capri review` fetches a pull request and its changed-file patches, asks a configured Capri provider for a review, validates comment locations against the right side of each diff hunk, and creates a GitHub review using the pull request's current head commit.

## Local use

Choose an OpenAI- or Anthropic-compatible provider already saved in Capri and pass its ID and model:

```sh
export GITHUB_TOKEN=github_pat_...
capri review owner/repo#42 --provider openrouter --model openai/example-model
```

You can also pass a pull request URL:

```sh
capri review https://github.com/owner/repo/pull/42 --provider openrouter --model openai/example-model
```

The provider is loaded from Capri's default data directory, the same directory used by the server. To print the review JSON without posting it, add `--dry-run`.

For CI or another environment without a saved Capri provider, configure an OpenAI-compatible or Anthropic-compatible endpoint:

| Variable | Required | Description |
| --- | --- | --- |
| `GITHUB_TOKEN` or `GH_TOKEN` | Yes | Token that can read the pull request and create reviews. |
| `CAPRI_REVIEW_BASE_URL` | Yes | Provider base URL; include `/v1` for OpenAI-compatible endpoints. |
| `CAPRI_REVIEW_API_KEY` | No | Provider API key. If unset, no authorization header is sent. |
| `CAPRI_REVIEW_KIND` | No | `openai` (default) or `anthropic`. |
| `CAPRI_REVIEW_MODEL` | Yes | Model ID to use. `--model` overrides this value. |
| `GITHUB_API_URL` | No | GitHub API base URL; defaults to `https://api.github.com`. |

Review requests include the PR title, up to 4,000 characters of its body, and up to 120,000 patch characters. Files without a patch are omitted and noted in the prompt and review summary. If the diff exceeds the cap, the review notes that it was truncated. Model comments are posted only when their paths and line numbers match context or added lines in the supplied patches; a summary review is still posted when no comments pass validation.

## GitHub Actions

Copy this workflow to `.github/workflows/capri-review.yml`. The Cargo package and installed binary are both named `capri`.

```yaml
name: Capri review

on:
  pull_request:
    types: [opened, reopened, synchronize]

permissions:
  contents: read
  pull-requests: write

jobs:
  review:
    runs-on: ubuntu-latest
    steps:
      - name: Install Capri
        run: cargo install --locked --git https://github.com/lainarchive/Capri capri
      - name: Review pull request
        run: capri review "${{ github.repository }}#${{ github.event.pull_request.number }}"
        env:
          GITHUB_TOKEN: ${{ secrets.GITHUB_TOKEN }}
          CAPRI_REVIEW_BASE_URL: ${{ secrets.CAPRI_REVIEW_BASE_URL }}
          CAPRI_REVIEW_API_KEY: ${{ secrets.CAPRI_REVIEW_API_KEY }}
          CAPRI_REVIEW_KIND: ${{ secrets.CAPRI_REVIEW_KIND }}
          CAPRI_REVIEW_MODEL: ${{ secrets.CAPRI_REVIEW_MODEL }}
```
