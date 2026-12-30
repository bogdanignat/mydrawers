const REQUIRED = [
  "MYDRAWERS_PUBLIC_URL",
  "LITESTREAM_BUCKET",
  "LITESTREAM_ENDPOINT",
  "LITESTREAM_REGION",
  "LITESTREAM_PATH",
  "LITESTREAM_ACCESS_KEY_ID",
  "LITESTREAM_SECRET_ACCESS_KEY",
] as const;

const OPTIONAL = [
  "MYDRAWERS_MODULES",
  "MYDRAWERS_ADMIN_EMAIL",
  "MYDRAWERS_ADMIN_PASSWORD",
  "MYDRAWERS_OAUTH_DCR",
  "GOOGLE_CLIENT_ID",
  "GOOGLE_CLIENT_SECRET",
  "MYDRAWERS_S3_ENDPOINT",
  "MYDRAWERS_S3_BUCKET",
  "MYDRAWERS_S3_REGION",
  "MYDRAWERS_S3_ACCESS_KEY_ID",
  "MYDRAWERS_S3_SECRET_ACCESS_KEY",
  "MYDRAWERS_FILES_QUOTA_GB",
] as const;

export type Settings = Record<(typeof REQUIRED)[number], string> &
  Partial<Record<(typeof OPTIONAL)[number], string>>;

/** The variables of the container. Without a bucket, its data would be lost at every stop. */
export function containerEnv(settings: Settings): Record<string, string> {
  const env: Record<string, string> = { MYDRAWERS_CLIENT_IP_HEADER: "CF-Connecting-IP" };
  for (const name of REQUIRED) {
    const value = settings[name];
    if (!value) throw new Error(`${name} is not set`);
    env[name] = value;
  }
  for (const name of OPTIONAL) {
    const value = settings[name];
    if (value) env[name] = value;
  }
  return env;
}
