# Stop sharing / remove a member

You cut off one member. Their device loses the shared vault.

1. Open **Settings → Shared**, then **Members**.

<img src="stop-sharing-remove-a-member-1-mac.png" alt="Shared settings with Members marked">

2. Press **Revoke** next to the member.

<img src="stop-sharing-remove-a-member-2-mac.png" alt="Member list with Revoke marked next to Alex Demo">

3. Confirm the revoke question.

<img src="stop-sharing-remove-a-member-3-mac.png" alt="Member tokens after Alex Demo was removed">

<div class="done">

**Done.** That member is gone from the list.

<img src="stop-sharing-remove-a-member-done-mac.png" alt="Member tokens showing only this device after the revoke">

</div>

## If it goes wrong

- Unused invite: press **Revoke invite**.
- Need them back: mint a new invite.
- **Wipe shared vault…** deletes the vault for everyone. That cannot be undone.

<details>
<summary>More detail</summary>

A revoked member's device deletes its local copy when it next sees the revoke. A wrong token does not delete a vault.

</details>
