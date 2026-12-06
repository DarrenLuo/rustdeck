import { apiFetch } from "./client";
import type { LoginAccessResponse, LoginResponse, User } from "./types";

function webDeviceInfo(): { name: string; os: string } {
  const ua = typeof navigator !== "undefined" ? navigator.userAgent : "";
  let os = "Web";
  if (/Windows/i.test(ua)) os = "Windows Web";
  else if (/Mac OS X|Macintosh/i.test(ua)) os = "macOS Web";
  else if (/Android/i.test(ua)) os = "Android Web";
  else if (/iPhone|iPad|iPod/i.test(ua)) os = "iOS Web";
  else if (/Linux/i.test(ua)) os = "Linux Web";
  return { name: "Web Console", os };
}

export async function login(
  username: string,
  password: string,
): Promise<LoginResponse> {
  return apiFetch<LoginResponse>("/api/login", {
    method: "POST",
    skipAuth: true,
    skipUnauthorizedEvent: true,
    body: {
      username: username.trim(),
      password,
      deviceInfo: webDeviceInfo(),
      type: "web-console",
    },
  });
}

export async function loginWith2fa(
  username: string,
  secret: string,
  tfaCode: string,
): Promise<LoginAccessResponse> {
  return apiFetch<LoginAccessResponse>("/api/login", {
    method: "POST",
    skipAuth: true,
    skipUnauthorizedEvent: true,
    body: {
      username: username.trim(),
      secret,
      tfaCode: tfaCode.trim(),
      deviceInfo: webDeviceInfo(),
      type: "web-console",
    },
  });
}

export async function getCurrentUser(): Promise<User> {
  return apiFetch<User>("/api/currentUser", {
    method: "POST",
    body: {},
  });
}

export async function logout(): Promise<void> {
  await apiFetch("/api/logout", {
    method: "POST",
    body: {},
    skipUnauthorizedEvent: true,
  });
}

export async function getSetupStatus(): Promise<{ initialized: boolean }> {
  return apiFetch<{ initialized: boolean }>("/api/console/setup/status", {
    method: "GET",
    skipAuth: true,
    skipUnauthorizedEvent: true,
  });
}

export async function completeInitialSetup(input: {
  setup_token: string;
  username: string;
  password: string;
  display_name?: string;
}): Promise<LoginAccessResponse> {
  const dev = webDeviceInfo();
  return apiFetch<LoginAccessResponse>("/api/console/setup/init", {
    method: "POST",
    skipAuth: true,
    skipUnauthorizedEvent: true,
    body: {
      setup_token: input.setup_token.trim(),
      username: input.username.trim(),
      password: input.password,
      display_name: input.display_name?.trim() || "",
      device_name: dev.name,
      device_os: dev.os,
    },
  });
}

export async function changePassword(
  oldPassword: string,
  newPassword: string,
): Promise<{ ok: boolean }> {
  return apiFetch<{ ok: boolean }>("/api/console/change-password", {
    method: "POST",
    skipUnauthorizedEvent: true,
    body: {
      old_password: oldPassword,
      new_password: newPassword,
    },
  });
}
