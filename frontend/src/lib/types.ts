export type UserStatus = "ONLINE" | "IDLE" | "OFFLINE";

/** A GravNet user, as returned by the backend. Timestamps are ISO 8601 (UTC). */
export type User = {
  id: number;
  username: string;
  email: string | null;
  avatar_url: string;
  steam_id: string;
  bio: string;
  reputation: number;
  status: UserStatus;
  joined: string;
  last_seen: string;
  /** Hides the bio, reputation, threads and posts from everyone but the user and staff. */
  private: boolean;
};

/** The logged-in user, from `GET /users/me`: their own account plus effective permissions. */
export type CurrentUser = User & {
  /** Bit flags; see `@/lib/permissions`. */
  permissions: number;
};

/** Dashboard statistics, from `GET /admin/stats`. */
export type AdminStats = {
  users: {
    registered: number;
    /** Users currently ONLINE. */
    active: number;
  };
  forum: {
    /** Posts made in the past 7 days. */
    posts_week: number;
  };
  store: {
    /** Paid purchases in the past 7 days. */
    purchases_week: number;
    /** Revenue in the past 7 days per currency (minor units), excluding refunds. */
    income_week: { currency: string; amount: number }[];
  };
};

/** A charted statistic on the admin dashboard. */
export type ChartMetric = "purchases" | "income" | "active_users" | "registered_users";

/** One window of a dashboard chart. */
export type ChartPoint = {
  /** Start of the window (UTC). */
  start: string;
  /** `null` if the window wasn't collected (e.g. the backend was down). */
  value: number | null;
  /**
   * Income: `{ currency, by_currency: { [currency]: minor units } }`.
   * Registered users: `{ new }`, users who joined that day.
   */
  detail?: { currency?: string; by_currency?: Record<string, number>; new?: number };
};

export type ChartSeries = {
  /** Length of each window. */
  step_seconds: number;
  /** When the latest point was collected; `null` before the first collection. */
  updated_at: string | null;
  /** Every charted window, oldest first. */
  points: ChartPoint[];
};

/** The dashboard's charts, as collected in the background (docs/ADMIN.md). */
export type DashboardCharts = {
  /** Currency income is converted into, lowercase. */
  currency: string;
  generated_at: string;
  /** Receipts per 6 hours, past 7 days. */
  purchases: ChartSeries;
  /** Income per 6 hours in `currency` (minor units), past 7 days. */
  income: ChartSeries;
  /** Users seen per hour, past 24 hours. */
  active_users: ChartSeries;
  /** Registered users at the end of each day, past 7 days. */
  registered_users: ChartSeries;
};

export type UsergroupEffect = "halo" | "rainbow" | "flash" | "none";

/** The parts of a usergroup needed to display it, e.g. as a chip on a profile. */
export type UsergroupBadge = {
  id: number;
  name: string;
  effect: UsergroupEffect;
  /** Hex color, e.g. `#e5484d`. */
  color: string;
  icon_url: string | null;
};

/** A usergroup in full, from `GET /admin/usergroups` (needs Usergroup Management). */
export type Usergroup = UsergroupBadge & {
  /** Ids of the users in this group. */
  members: number[];
  /** Permission bit flag; see `Permission`. */
  permissions: number;
  created_at: string;
  last_updated: string | null;
};

/** A member of a usergroup, from `GET /admin/usergroups/{id}/members`. */
export type UsergroupMember = {
  id: number;
  username: string;
  avatar_url: string;
  /** When they joined the group. */
  added_at: string;
};

/** A usergroup's editable fields, sent to `POST`/`PUT /admin/usergroups`. */
export type UsergroupDetails = Pick<Usergroup, "name" | "effect" | "color" | "permissions" | "icon_url">;

/**
 * A user's public profile, from `GET /users/{id}`. Excludes the email; `status` accounts
 * for inactivity (idle after 5 minutes, offline after 15). A private profile's `bio` and
 * `reputation` are `null` unless the viewer is the user or staff.
 */
export type UserProfile = Omit<User, "email" | "bio" | "reputation"> & {
  bio: string | null;
  reputation: number | null;
  usergroups: UsergroupBadge[];
  /** The ban in effect, if any; public, but without who issued it. */
  ban: Pick<Punishment, "reason" | "created_at" | "ends"> | null;
};

/** BAN: everything but support is off-limits. SUSPEND: temporary; no posting or messaging. */
export type PunishmentKind = "BAN" | "SUSPEND";

/** A ban or suspension, from `GET /users/{id}/punishments` (docs/USERS.md "User Punishment"). */
export type Punishment = {
  id: number;
  kind: PunishmentKind;
  reason: string;
  created_at: string;
  /** `null` for a permanent ban. */
  ends: string | null;
  /** Enforced right now (not lifted, not ended). */
  in_effect: boolean;
  /** Only shown to staff; `null` for the backend shell or a deleted account. */
  issuer: { id: number; username: string } | null;
  /** Set when it was lifted early. */
  lifted_at: string | null;
  lifted_by: { id: number; username: string } | null;
  lift_reason: string | null;
};

/**
 * A user as listed by `GET /users/search`: public profile basics plus their post count.
 * Private users' `reputation` and `post_count` are `null`.
 */
export type UserSearchResult = Pick<
  UserProfile,
  "id" | "username" | "avatar_url" | "reputation" | "status" | "joined" | "last_seen" | "usergroups"
> & {
  post_count: number | null;
};

/** The profile settings a user changes at `/settings`, sent to `PATCH /users/me`. */
export type ProfileSettings = Pick<User, "bio" | "private">;

/** Which of a user's writing to list on their profile: threads they started, or their replies. */
export type AuthoredKind = "thread" | "post";

/** Order of a user's threads and posts: newest, oldest, most or least reputation. */
export type AuthoredSort = "new" | "old" | "reputation+" | "reputation-";

/** Filters for `GET /users/{id}/posts`. Blank values are ignored. */
export type AuthoredFilters = {
  kind: AuthoredKind | "";
  /** Part of the thread title or post content. */
  q: string;
  sort: AuthoredSort | "";
};

/** A thread or reply previewed on its author's profile, from `GET /users/{id}/posts`. */
export type Authored = {
  /** The thread's first post, standing for the thread; otherwise a reply. */
  is_thread: boolean;
  post_id: number;
  thread_id: number;
  thread_title: string;
  category_id: number;
  category_name: string;
  /** The start of the post's Markdown (300 characters at most). */
  excerpt: string;
  created_at: string;
  edited: string | null;
  /** Likes minus dislikes. */
  reputation: number;
};

/** One page of a user's threads and posts. */
export type AuthoredPage = { items: Authored[]; has_more: boolean };

/** `last_activity` filter: seen within this window (`online` = currently online). */
export type LastActivity = "online" | "hour" | "day" | "week" | "month";

/** `sort_by` for user search: most / least reputation, or most posts. */
export type UserSort = "reputation+" | "reputation-" | "posts";

/** Filters for `GET /users/search`. Blank values are ignored. */
export type UserSearchFilters = {
  name?: string;
  id?: string;
  /** Usergroup id. */
  usergroup?: string;
  last_activity?: LastActivity | "";
  sort_by?: UserSort | "";
};

export type LoadingScreenStyle = "aero" | "sleek";

/** The loading screen settings, from `GET /loading-screen`. Shared by every server. */
export type LoadingScreenConfig = {
  id: number;
  style: LoadingScreenStyle;
};

/** A Garry's Mod server, as returned by the backend (never includes its access key). */
export type Server = {
  id: number;
  name: string;
  description: string;
  /** Empty until the server's first heartbeat. */
  gamemode: string;
  splash_url: string | null;
  icon_url: string | null;
  /** Hex color, e.g. `#3b82f6`. */
  color: string;
  connection_address: string;
  /** Empty until the server's first heartbeat. */
  map: string;
  last_heartbeat: string | null;
  linked: boolean;
  created_at: string;
};

/** A player's record on one server, kept up to date by the addon. */
export type UserPlayer = {
  id: number;
  server_id: number;
  steam_id: string;
  user_id: number | null;
  ingame_name: string;
  /** Equals `first_joined` until the player returns. */
  last_logon: string;
  first_joined: string;
  ingame_usergroup: string;
  /** Gamemode-specific data, e.g. `{ darkrp_money: 5000 }`. */
  stats: Record<string, unknown>;
  /** Minutes. */
  time_played: number;
};

/** The player who is loading in. */
export type LoadingScreenPlayer = {
  steam_id: string;
  /** GravNet username, else the in-game name, else the Steam name. */
  name: string;
  avatar_url: string | null;
  user_id: number | null;
  /** Their record on this server; `null` on their first visit. */
  record: UserPlayer | null;
};

/** Everything one server's loading screen shows, from `GET /servers/{id}/loading-screen`. */
export type LoadingScreenData = {
  style: LoadingScreenStyle;
  server: Server;
  /** `null` when the page was opened without a valid SteamID64. */
  player: LoadingScreenPlayer | null;
};

/** A notable member of the community, shown on the homepage. */
export type KeyFigure = {
  /** Their GravNet account, if they have one. Absent otherwise. */
  user_id?: number;
  name: string;
  /** Image URL; empty for none. */
  profile_picture: string;
  role: string;
  description: string;
};

/** The community this deployment serves, from `GET /community`. */
/** `GET /demo`: whether this deployment is a demo (docs/DEMO.md). */
export type DemoStatus = {
  enabled: boolean;
  /** When what non-admins created is next cleared; `null` unless `enabled`. */
  next_reset: string | null;
};

export type Community = {
  id: number;
  name: string;
  description: string;
  logo_url: string | null;
  /** Image URL shown behind the homepage header. */
  splash_background: string | null;
  external_links: string[];
  key_figures: KeyFigure[];
  /** Whether the addon keeps users banned on GravNet off the community's game servers. */
  ban_from_servers: boolean;
  created_at: string;
  last_updated: string | null;
};

/** The editable parts of the community, sent to `PUT /community`. */
export type CommunityDetails = Pick<
  Community,
  "name" | "description" | "logo_url" | "splash_background" | "external_links" | "key_figures" | "ban_from_servers"
>;

/** The parts of a server admins edit, sent to `POST /servers` and `PUT /servers/{id}`. */
export type ServerDetails = Pick<
  Server,
  "name" | "description" | "splash_url" | "icon_url" | "color" | "connection_address"
>;

/** A server with a newly generated access key; the only time the backend returns the key. */
export type ServerWithAccessKey = {
  server: Server;
  access_key: string;
};

/** A top-level grouping on the forum homepage. */
export type ForumSection = {
  id: number;
  name: string;
  /** Hex color. */
  accent: string;
  icon_url: string | null;
  /** Max 256 characters. */
  description: string;
  /** Listed highest to lowest; -1 is always last. */
  position: number;
  created_at: string;
  last_updated: string | null;
};

export type ForumCategory = {
  id: number;
  name: string;
  section_id: number;
  /** Max 256 characters. */
  description: string;
  /** Prevents new threads from being created. */
  locked: boolean;
  /** Same ordering rules as `ForumSection`. */
  position: number;
  created_at: string;
  last_updated: string | null;
};

export type ForumThread = {
  id: number;
  author_id: number;
  category_id: number;
  title: string;
  /** Id of the thread's first post. */
  thread_post_id: number;
  created_at: string;
  last_activity: string;
  /** Prevents any changes to the thread. */
  locked: boolean;
  /** Listed before non-sticky threads. */
  sticky: boolean;
  /** Users can copy this thread as a template for new threads. */
  allow_template: boolean;
};

export type ForumPost = {
  id: number;
  author_id: number;
  thread_id: number;
  content: string;
  created_at: string;
  edited: string | null;
  /** Ids of users who liked the post. */
  likes: number[];
  dislikes: number[];
  /** Files attached when the post was written. */
  attachments: Attachment[];
};

/** A user's vote on a post: +1 or -1 to the author's reputation. */
export type PostVote = "like" | "dislike";

/** The author fields the forum displays next to threads and posts. */
export type ForumAuthor = Pick<User, "id" | "username" | "avatar_url">;

/** A category with its activity, as listed on the forum homepage. */
export type ForumCategorySummary = ForumCategory & {
  thread_count: number;
  post_count: number;
  /** The most recently active thread, if any. */
  latest: { id: number; title: string; last_activity: string; author: ForumAuthor } | null;
};

/** The forum homepage, from `GET /forum`. Sections and categories are in display order. */
export type ForumHome = {
  sections: (ForumSection & { categories: ForumCategorySummary[] })[];
  stats: { threads: number; posts: number; members: number; online: number };
};

/** A thread as listed in its category. */
export type ForumThreadSummary = ForumThread & { author: ForumAuthor; replies: number };

/**
 * A page of a category, from `GET /forum/categories/{id}?page=`: 25 threads, stickies first,
 * then most recently active. `page` (from 1) is the page shown, the last if the one asked for
 * is past the end; `pages` is how many there are (at least 1).
 */
export type ForumCategoryPage = {
  category: ForumCategory;
  section: ForumSection;
  threads: ForumThreadSummary[];
  page: number;
  pages: number;
};

export type ForumPostWithAuthor = ForumPost & { author: ForumAuthor };

/**
 * A page of a thread, from `GET /forum/threads/{id}?page=` (or `?post=`, for the page holding
 * that post): 20 posts, the first post then replies oldest first, so only page 1 has the first
 * post. `page` and `pages` as for `ForumCategoryPage`.
 */
export type ForumThreadPage = {
  category: ForumCategory;
  section: ForumSection;
  thread: ForumThread;
  posts: ForumPostWithAuthor[];
  page: number;
  pages: number;
};

/** Sent to `POST /forum/sections`. */
export type ForumSectionDetails = Pick<ForumSection, "name" | "accent" | "icon_url" | "description" | "position">;

/** Sent to `POST /forum/categories`. */
export type ForumCategoryDetails = Pick<ForumCategory, "name" | "section_id" | "description" | "locked" | "position">;

// Support (docs/SUPPORT.md)

export type TicketCategory = "OTHER" | "USER_REPORT" | "SUGGESTION" | "BUG_REPORT" | "USER_ISSUE";

export type SupportStatus = "OPEN" | "AWAITING_USER" | "AWAITING_ADMIN" | "RESOLVED" | "CLOSED";

export type FaqCategory = "GENERAL" | "SUPPORT" | "STORE" | "FORUM" | "USER" | "COMMUNITY";

/** The user fields the support pages display next to tickets, messages and FAQs. */
export type UserRef = Pick<User, "id" | "username" | "avatar_url">;

export type SupportTicket = {
  id: number;
  title: string;
  /** Short description, max 256 characters. */
  subject: string;
  user_id: number;
  /** Other users the ticket involves. */
  associated_user_ids: number[];
  initial_message_id: number;
  created_at: string;
  last_updated: string;
  category: TicketCategory;
  status: SupportStatus;
  resolved_at: string | null;
  closed_at: string | null;
  /** Who resolved or closed it; `null` when closed automatically. */
  closed_by: number | null;
  /** Support team members who have responded to or changed the ticket. */
  responders: number[];
};

/** A ticket as listed by `GET /support/tickets` and `GET /support/admin/tickets`. */
export type TicketSummary = SupportTicket & {
  author: UserRef;
  /** Messages the requester can see. */
  message_count: number;
};

export type SupportMessage = {
  id: number;
  author_id: number;
  created_at: string;
  last_updated: string;
  content: string;
  /** What the message said before its one allowed edit. */
  previous_content: string | null;
  ticket_id: number;
  /** Only the support team sees internal messages. */
  is_internal: boolean;
  /** Files attached when the message was written. */
  attachments: Attachment[];
};

export type SupportMessageWithAuthor = SupportMessage & { author: UserRef };

/** A ticket page, from `GET /support/tickets/{id}`. Messages oldest first. */
export type TicketPage = {
  ticket: SupportTicket;
  author: UserRef;
  associated_users: UserRef[];
  responders: UserRef[];
  closed_by_user: UserRef | null;
  messages: SupportMessageWithAuthor[];
  /** Whether the requester is on the Support Team. */
  support: boolean;
};

/** Sent to `POST /support/tickets`. */
export type TicketDetails = Pick<SupportTicket, "title" | "subject" | "category" | "associated_user_ids"> & {
  /** The initial message, Markdown. */
  content: string;
  /** IDs of uploaded files to attach to the initial message. */
  attachments: string[];
};

/** Filters for ticket lists. Blank values are ignored. */
export type TicketFilters = {
  status?: SupportStatus | "";
  category?: TicketCategory | "";
  /** Updated within this window. */
  activity?: TicketActivity | "";
  sort?: TicketSort | "";
};

export type TicketActivity = "day" | "week" | "month";

export type TicketSort = "latest" | "oldest" | "created";

export type Faq = {
  id: number;
  title: string;
  /** Max 256 characters. */
  subject: string;
  category: FaqCategory;
  /** Markdown. */
  description: string;
  created_at: string;
  last_updated: string;
  created_by: number;
  editors: number[];
};

/** An FAQ with its creator and editors, from `GET /support/faqs`. */
export type FaqWithPeople = Faq & {
  creator: UserRef;
  editor_users: UserRef[];
};

/** Sent to `POST /support/faqs` and `PUT /support/faqs/{id}`. */
export type FaqDetails = Pick<Faq, "title" | "subject" | "category" | "description">;

// Store (docs/STORE.md)

/** What an item gives the buyer in-game. */
export type Reward =
  | {
      type: "usergroup";
      /** Must be one of the store's `grantable_usergroups`. */
      usergroup: string;
      /** Permanent when absent. */
      duration_seconds?: number | null;
    }
  | { type: "darkrp_money"; amount: number }
  | { type: "weapon"; class: string };

export type RewardType = Reward["type"];

/** A server's store. Named after the server unless `override_name` is set. */
export type ItemStore = {
  id: number;
  server_id: number;
  /** Hidden from `/store` and nothing can be bought while false. */
  enabled: boolean;
  /** ISO 4217, lowercase, e.g. `usd`. Applies to every item. */
  currency: string;
  override_name: string | null;
  /** Shown at the top of the store page. */
  store_message: string | null;
  /** Garry's Mod usergroups items may grant. Only Elevated Control changes it. */
  grantable_usergroups: string[];
  /**
   * What happens to delivered DarkRP money when a purchase is refunded or disputed: left with
   * the player (`KEEP`, the default), or taken back as far as their balance allows (`DEDUCT`).
   */
  money_on_revoke: MoneyOnRevoke;
  created_at: string;
  last_updated: string | null;
};

export type MoneyOnRevoke = "KEEP" | "DEDUCT";

/** A store as listed, with what's in it and the store-wide discount in force. */
export type StoreSummary = ItemStore & {
  /** Items that aren't archived. */
  item_count: number;
  /** Sum of the active store-wide discounts, 0 to 100. */
  store_discount: number;
};

export type StoreWithServer = StoreSummary & { server: Server };

export type StoreDiscount = {
  id: number;
  store_id: number;
  /** Percent off, added to each item's own discount. */
  discount: number;
  message: string;
  created_at: string;
  last_updated: string | null;
  starts_at: string | null;
  /** Indefinite when `null`. */
  ends_at: string | null;
  /** Whether now is within `starts_at`/`ends_at`. */
  active: boolean;
};

export type StoreItem = {
  id: number;
  store_id: number;
  name: string;
  /** Plain text. */
  short_description: string;
  /** Markdown. */
  full_description: string;
  image_url: string | null;
  /** Ascending. */
  sort_order: number;
  created_at: string;
  last_updated: string | null;
  /** Listed but not buyable while false. */
  available: boolean;
  archived: boolean;
  /** Minor units of the store's currency (e.g. cents). */
  price: number;
  /** Percent off, before store-wide discounts. */
  discount: number;
  /** Limited releases; `null` is unlimited. */
  starting_stock: number | null;
  /** Excludes stock reserved by pending purchases. */
  remaining_stock: number | null;
  /** Purchases one user may make; `null` is unlimited. */
  max_per_user: number | null;
  all_time_purchases: number;
  rewards: Reward[];
};

/** An item with its price after every discount. */
export type PricedItem = StoreItem & {
  /** The item's discount plus the store's, capped at 100. */
  total_discount: number;
  /** Minor units, after `total_discount`. */
  final_price: number;
};

/** A store page, from `GET /store/{id}`. Only active discounts; items in display order. */
export type StorePage = StoreWithServer & {
  discounts: StoreDiscount[];
  items: PricedItem[];
};

/** Whether the current user may buy an item, from `GET /store/{id}/items/{id}`. */
export type Eligibility = {
  /** Paid and pending purchases of this item by the user. */
  purchased: number;
  can_buy: boolean;
  /** Why not, when `can_buy` is false. */
  reason: string | null;
};

export type ItemPage = {
  store: StoreSummary;
  server: Server;
  item: PricedItem;
  /** `null` when logged out. */
  buyer: Eligibility | null;
};

export type PurchaseStatus = "PENDING" | "PAID" | "CANCELLED";

/** A checkout attempt, from `POST /store/purchases/{id}/cancel`. */
export type Purchase = {
  id: number;
  store_id: number;
  item_id: number;
  buyer_id: number;
  steam_id: string;
  status: PurchaseStatus;
  stripe_checkout_session_id: string | null;
  stripe_payment_intent_id: string | null;
  quantity: number;
  list_price: number;
  discount_percentage: number;
  price: number;
  currency: string;
  rewards: Reward[];
  stock_reserved: boolean;
  created_at: string;
  completed_at: string | null;
};

/** The answer to `POST /store/{id}/items/{id}/checkout`. */
export type Checkout = {
  purchase_id: number;
  /** The Stripe Checkout page to send the buyer to. */
  url: string;
};

export type ReceiptStatus = "PAID" | "REFUNDED" | "DISPUTED";

export type FulfillmentStatus = "PENDING" | "FULFILLED" | "FAILED" | "REVOKED";

export type Receipt = {
  id: number;
  /** Staff only: absent from `GET /store/purchases`. */
  stripe_checkout_session_id?: string;
  /** Staff only: absent from `GET /store/purchases`. */
  stripe_payment_intent_id?: string;
  buyer_id: number;
  /** `null` once the item was deleted along with its server. */
  item_id: number | null;
  item_name: string;
  store_id: number | null;
  server_id: number | null;
  store_name: string;
  quantity: number;
  status: ReceiptStatus;
  purchased_at: string;
  /** Minor units, before discounts. */
  list_price: number;
  discount_percentage: number;
  /** Minor units, what was charged (before any tax). */
  price: number;
  currency: string;
  status_changed_at: string | null;
  /**
   * How its dispute ended, once it has: Stripe's dispute status (`won`, `lost`, or
   * `warning_closed` for an inquiry closed without a chargeback).
   */
  dispute_outcome: string | null;
};

/** Delivery of a receipt's rewards in-game, done by the server's addon. */
export type Fulfillment = {
  id: number;
  receipt_id: number;
  buyer_id: number;
  steam_id: string;
  item_id: number | null;
  server_id: number;
  rewards: Reward[];
  status: FulfillmentStatus;
  attempts: number;
  last_error: string | null;
  created_at: string;
  fulfilled_at: string | null;
  revoked_at: string | null;
  revocation_applied_at: string | null;
  /** DarkRP money the addon took back when revoking it (its store takes money back), if any. */
  money_reclaimed: number | null;
};

/** A receipt with its buyer and delivery, from `GET /store/purchases` and `GET /admin/store/receipts`. */
export type ReceiptView = Receipt & {
  buyer: UserRef;
  fulfillment: Fulfillment | null;
  /** Staff only: absent from `GET /store/purchases`. `null` until Stripe reports a refund of the payment. */
  refunds?: PaymentRefunds | null;
};

/** What Stripe has refunded of a receipt's payment, as it last reported. */
export type PaymentRefunds = {
  /** Minor units: what Stripe captured, tax included. */
  amount_charged: number;
  /** Minor units: refunds that succeeded or are under way. Failed and cancelled ones don't count. */
  amount_refunded: number;
  /** Stripe's status of the latest refund: `pending`, `requires_action`, `succeeded`, `failed` or `canceled`. */
  latest_status: string | null;
  /** Why the latest refund failed, if it did (e.g. `expired_or_canceled_card`). */
  latest_failure_reason: string | null;
  failed_refunds: number;
};

/** A page of `GET /admin/store/receipts`, newest first. `next_cursor` is `null` on the last page. */
export type ReceiptPage = {
  items: ReceiptView[];
  next_cursor: string | null;
};

/** Filters for `GET /admin/store/receipts`. Blank values are ignored. */
export type ReceiptFilters = {
  status?: ReceiptStatus | "";
  /** Store id. */
  store?: string;
  /** Buyer's user id. */
  buyer?: string;
};

/**
 * Paid purchases from a server's store that haven't been delivered yet, from
 * `GET /admin/store/servers/{id}/undelivered`. A server can't be deleted while it has any.
 */
export type UndeliveredPurchases = {
  count: number;
  /** The server's store, if it has one. */
  store_id: number | null;
};

/** What `POST /admin/store/servers/{id}/undelivered/refund` did. */
export type MassRefundResult = {
  /** Receipts refunded by this run. */
  refunded: number;
  /** Receipts that couldn't be refunded, and why. */
  failed: { receipt_id: number; error: string }[];
  /** Paid purchases still undelivered: the failed ones, and any left for another run. */
  remaining: number;
};

/** A store's management page, from `GET /admin/store/{id}`: every discount and unarchived item. */
export type AdminStorePage = StoreWithServer & {
  discounts: StoreDiscount[];
  items: PricedItem[];
};

/** Sent to `POST /admin/store` (with `server_id`) and `PUT /admin/store/{id}`. */
export type StoreDetails = Pick<ItemStore, "enabled" | "currency" | "override_name" | "store_message"> &
  /** Omitted keeps the current setting (`KEEP` for a new store). */
  Partial<Pick<ItemStore, "money_on_revoke">>;

/** Sent to `POST /admin/store/{id}/items` and `PUT /admin/store/{id}/items/{id}`. */
export type ItemDetails = Pick<
  StoreItem,
  | "name"
  | "short_description"
  | "full_description"
  | "image_url"
  | "sort_order"
  | "available"
  | "price"
  | "discount"
  | "starting_stock"
  | "max_per_user"
  | "rewards"
>;

/** Sent to `POST /admin/store/{id}/discounts` and `PUT /admin/store/{id}/discounts/{id}`. */
export type DiscountDetails = Pick<StoreDiscount, "discount" | "message" | "starts_at" | "ends_at">;

// Storage (docs/STORAGE.md)

/** A file attached to a forum post, support message or private message. See `fileUrl` in `@/lib/files`. */
export type Attachment = {
  /** The user whose folder it's in, or -1 for community files. */
  owner_id: number;
  id: string;
  name: string;
  content_type: string;
  /** Bytes. */
  size: number;
};

/** An uploaded file, from `POST /file/upload` and `POST /file/{owner_id}/{id}/complete`. */
export type StoredFile = Attachment & {
  /** Where to fetch it; stable across storage providers. */
  url: string;
  status: "PENDING" | "READY";
  uploaded_by: number | null;
  created_at: string;
  completed_at: string | null;
};

// Notifications (docs/NOTIFICATIONS.md)

export type NotificationType = "SUPPORT" | "STORE" | "FORUM" | "ACCOUNT" | "SYSTEM" | "MESSAGE";

/** One of the current user's notifications. `title` and `body` are plain text: never render them as Markdown or HTML. */
export type Notification = {
  id: number;
  user_id: number;
  type: NotificationType;
  /** At most 128 characters. */
  title: string;
  /** At most 512 characters. */
  body: string | null;
  /** Site-relative path starting with a single "/", or `null` when there is nothing to link to (e.g. a deleted thread). */
  url: string | null;
  /** Bumped when a repeat collapses into this notification. */
  created_at: string;
  /** `null` while unread. */
  read_at: string | null;
};

/** A page of `GET /notifications`, newest first. `next_cursor` is `null` on the last page. */
export type NotificationPage = {
  notifications: Notification[];
  next_cursor: string | null;
};

/** The `/notifications` filters, from the URL. */
export type NotificationFilters = {
  unread: boolean;
  type: NotificationType | "";
};

// Private messages (docs/PRIVATE_MESSAGES.md)

/** A private message. Content is sanitized Markdown. */
export type PrivateMessage = {
  id: number;
  author_id: number;
  recipient_id: number;
  content: string;
  /** Hidden from both users 24 hours after `created_at`. */
  temporary: boolean;
  /** `null` until the recipient opens the chat. */
  read_at: string | null;
  created_at: string;
  /** At most 3. */
  attachments: Attachment[];
};

/** One entry of the chat list: the other user and the chat's last message. */
export type Chat = {
  /** The other user. */
  user: UserRef;
  last_message_id: number;
  last_author_id: number;
  /** The start of the last message, as plain text. */
  preview: string;
  last_at: string;
  /** Messages the other user sent that the current user hasn't read. */
  unread_count: number;
};

/** A page of `GET /messages/chats`, most recent first. `next_cursor` is `null` on the last page. */
export type ChatPage = {
  items: Chat[];
  next_cursor: string | null;
  /** Whether the user has ever sent a message; until then the pages explain that staff can read them. */
  has_sent: boolean;
};

/** A page of `GET /messages/with/{user_id}`, newest first. `next_cursor` is `null` on the last page. */
export type MessageThread = {
  /** The other user. */
  user: UserRef;
  items: PrivateMessage[];
  next_cursor: string | null;
};

/** A private message as staff see it: still listed after either user deleted it or it expired. */
export type AdminMessage = PrivateMessage & {
  /** The author deleted the chat after it was sent. */
  deleted_by_author: boolean;
  /** The recipient deleted the chat after it was sent. */
  deleted_by_recipient: boolean;
  /** Either of the above. */
  deleted: boolean;
  /** Temporary and over 24 hours old, so hidden from both users. */
  expired: boolean;
};

/**
 * A page of `GET /messages/admin/{user_id}/chats`: every chat of `user`, including ones they
 * deleted and ones whose messages expired. Most recent first.
 */
export type AdminChatPage = {
  /** Whose chats these are. */
  user: UserRef;
  items: Chat[];
  next_cursor: string | null;
};

/** A page of `GET /messages/admin/{user_id}/with/{other_id}`, newest first, deleted and expired messages included. */
export type AdminMessageThread = {
  /** The user whose chats are being read. */
  user: UserRef;
  /** The other user in the chat. */
  other: UserRef;
  items: AdminMessage[];
  next_cursor: string | null;
};

/** Where and how to send a pending file's bytes. */
export type UploadTarget = {
  method: "PUT";
  url: string;
  /** Headers the request must carry, exactly as given. */
  headers: Record<string, string>;
  expires_at: string;
};

/** A legal document (terms, privacy policy, refund policy), from `GET /legal/{slug}`. */
export type LegalDocument = {
  slug: LegalSlug;
  title: string;
  /** Markdown. */
  body: string;
  /** `null` while it's still GravNet's default template. */
  last_updated: string | null;
  updated_by: number | null;
};

export type LegalSlug = "terms" | "privacy" | "refunds";
