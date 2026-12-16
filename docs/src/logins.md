# Logins, passwords and 2FA codes

![The Logins tab](images/03-passwords.png)

The **Logins** tab of a contact keeps website logins: a name, the website, username and password, and optionally a 2FA code.

- **Show / Hide** shows or hides the password.
- **Copy Username** and **Copy Password** copy to the clipboard. A copied password is cleared from the clipboard after 30 seconds, and locking the vault also wipes it.
- **Open** opens the website.

Showing or copying a saved login password asks for Face ID, Touch ID or the app PIN every time, or, on devices without those, the master password. After entering the master password, saved passwords stay available for a configurable time (30 minutes by default).

## Generating passwords

- **Generate Password** fills in a new password using your saved settings.
- **Options** opens the rules: **Random** (length 8–64, upper case, lower case, numbers, symbols, and "avoid look-alikes") or **Passphrase** (3–8 easy words), with a preview and **Use Password**.

## Password history

**History** appears once a login's password has been changed. Each earlier password is kept (up to 20, newest first) and stays hidden until you press **Show**.

## 2FA codes

**2FA Code (Off / On)** turns on time-based 6-digit codes (the codes from authenticator apps). Paste the setup key or the full `otpauth://totp/...` link. rContact shows the live code with a countdown and a **Copy Code** button. Turning it off removes the secret.

> Keeping 2FA secrets next to the password is convenient, but it means one vault holds both factors. For your most important accounts, consider keeping 2FA on a separate device.
