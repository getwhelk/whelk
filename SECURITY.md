# Security

## Report a vulnerability

Report a vulnerability in private. Use one of these two paths:

- **GitHub private vulnerability reporting.** Open the
  [Security tab](https://github.com/getwhelk/whelk/security) of the repository
  and select **Report a vulnerability**. Only the maintainer sees the report.
- **Email.** Write to [security@getwhelk.com](mailto:security@getwhelk.com).

Do not open a public issue, a discussion or a pull request for a vulnerability.
Do not put the details anywhere public until a fix ships.

A report must give:

- the part that the vulnerability affects: an app (and which platform), Whelk
  Server, a service (the license service, the push relay or getwhelk.com), or a
  library;
- the version or the commit;
- the steps to reproduce it, and what an attacker gets from it.

## What happens next

- A person reads each report and answers in three working days or less.
- The maintainer makes the fix in private and ships it in a release. A report
  through GitHub gets a security advisory, and a CVE when the problem needs one.
- The release notes say that the release includes a security fix.
- The release notes and the advisory give you credit if you want it.

## Test the services

Ask at security@getwhelk.com before you test the license service, the push relay
or getwhelk.com. The acceptable use policy (getwhelk.com/aup) forbids a probe of
these services without permission. You need no permission to test Whelk Server
or an app on hardware you own.

## Supported versions

Security fixes go to the newest release of each app and of Whelk Server.
