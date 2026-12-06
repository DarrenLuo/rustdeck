import type { addressbook as zhAddressbook } from "../zh-CN/addressbook";

export const addressbook: Record<keyof typeof zhAddressbook, string> = {
  // Address Books page
  "ab.loadDetailFailed": "Failed to load address book details",
  "ab.myAddressBook": "My Address Book",
  "ab.selectPrompt": "Select an address book from the left",
  "ab.sharedWith": "Shared with:",
  "ab.editSharedBtn": "Share Settings",
  "ab.deleteAbBtn": "Delete",
  "ab.searchPlaceholder": "Search peer ID, alias, note, tag...",
  "ab.addPeerBtn": "Add Peer",

  // Sidebar
  "ab.sidebar.title": "Address Books",
  "ab.sidebar.newShared": "New Shared",
  "ab.sidebar.personalDefault": "Personal default",
  "ab.sidebar.sharedHeading": "Shared ({count})",
  "ab.sidebar.owner": "Owner: {owner}",

  // Badges
  "ab.badge.personal": "Personal",
  "ab.badge.shared": "Shared",

  // Delete dialogs & notifications
  "ab.deleteAb.title": "Delete Shared Address Book",
  "ab.deleteAb.message": "Permanently delete shared address book \"{name}\" and all its peers and tags?",
  "ab.deleteAb.success": "Shared address book deleted",
  "ab.deleteAb.failed": "Failed to delete",
  "ab.deletePeer.title": "Remove Peer",
  "ab.deletePeer.message": "Remove {name} ({id}) from this address book?",
  "ab.deletePeer.confirm": "Remove",
  "ab.deletePeer.success": "Peer removed",
  "ab.deletePeer.failed": "Failed to remove peer",

  // Peer fields
  "ab.field.deviceId": "Device ID",
  "ab.field.deviceIdPlaceholder": "e.g. 123456789",
  "ab.field.alias": "Alias",
  "ab.field.aliasPlaceholder": "Display alias in client",
  "ab.field.hostname": "Hostname",
  "ab.field.username": "OS User",
  "ab.field.platform": "Platform",
  "ab.field.platformOther": "Other",
  "ab.field.note": "Note",
  "ab.field.tags": "Tags",
  "ab.field.forceRelay": "Always connect via relay server (forceAlwaysRelay)",

  // Peer modal
  "ab.peerModal.addTitle": "Add Peer to Address Book",
  "ab.peerModal.editTitle": "Edit Peer · {id}",
  "ab.peerModal.errIdRequired": "Please enter a Device ID",
  "ab.peerModal.addSuccess": "Peer added to address book",
  "ab.peerModal.updateSuccess": "Peer updated",
  "ab.peerModal.saveFailed": "Failed to save peer",

  // Peers table
  "ab.table.colAliasHost": "Alias / Host",
  "ab.table.colActions": "Actions",
  "ab.table.empty": "No peers match the current filter",
  "ab.table.forceRelayBadge": "Force Relay",
  "ab.table.unnamed": "Unnamed",
  "ab.table.connect": "Connect",
  "ab.table.editPeerTitle": "Edit Peer",
  "ab.table.removePeerTitle": "Remove Peer",

  // Tag bar & tag modal
  "ab.tags.filterLabel": "Tags:",
  "ab.tags.editTip": "Rename or change color",
  "ab.tags.clear": "Clear",
  "ab.tags.createBtn": "New Tag",
  "ab.tags.modalCreateTitle": "New Address Book Tag",
  "ab.tags.modalEditTitle": "Edit Tag · {name}",
  "ab.tags.fieldName": "Tag Name",
  "ab.tags.fieldNamePlaceholder": "e.g. Production / Office",
  "ab.tags.fieldColor": "Tag Color (synced as Flutter ARGB int)",
  "ab.tags.errNameRequired": "Please enter a tag name",
  "ab.tags.createSuccess": "Tag \"{name}\" created",
  "ab.tags.updateSuccess": "Tag updated",
  "ab.tags.saveFailed": "Failed to save tag",
  "ab.tags.deleteTitle": "Delete Tag",
  "ab.tags.deleteMessage": "Delete tag \"{name}\"? It will be removed from all peers in this address book.",
  "ab.tags.deleteSuccess": "Tag deleted",
  "ab.tags.deleteFailed": "Failed to delete tag",

  // Shared address book modal
  "ab.sharedModal.createTitle": "New Shared Address Book",
  "ab.sharedModal.editTitle": "Edit Shared Address Book · {name}",
  "ab.sharedModal.subtitle": "Assign Read Only (R), Read/Write (RW), or Full Control (F) access to members",
  "ab.sharedModal.fieldName": "Address Book Name",
  "ab.sharedModal.fieldNamePlaceholder": "e.g. Ops Server Room",
  "ab.sharedModal.fieldNote": "Description",
  "ab.sharedModal.fieldNotePlaceholder": "Optional description",
  "ab.sharedModal.fieldPassword": "Default Access Password (optional)",
  "ab.sharedModal.fieldPasswordPlaceholder": "Leave blank for no default password",
  "ab.sharedModal.membersLabel": "Shared Members",
  "ab.sharedModal.noCandidates": "No other users available to share with",
  "ab.sharedModal.ruleNone": "No access",
  "ab.sharedModal.errNameRequired": "Please enter a name for the shared address book",
  "ab.sharedModal.createSuccess": "Shared address book created",
  "ab.sharedModal.updateSuccess": "Shared address book updated",
  "ab.sharedModal.failed": "Operation failed",
};
