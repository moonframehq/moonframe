# Review Queue

The pull requests that wait for you, with how their checks stand. For the starter app.

From a checkout of this repository:

```sh
moonframe mod link examples/plugins/review-queue
```

- **Waiting for your review**: open ones, not drafts, that ask you by name.
- **Yours**: the ones you opened.
- Click one to open it in your browser.

It reads the app's own GitHub sign-in (`app.github`), so there is nothing more to
sign in to, and it sends GitHub nothing. It covers the project you are in, its 30
latest pull requests. One that asks only a team you are in is not listed. In
Moonframe 1.11.0 and older, which do not say who was asked, it lists every one
that still needs a review.
