-- Riftclip online match history: run once in Supabase (SQL Editor → New query
-- → paste → Run). Safe to run again: it only creates what is missing.
--
-- Two tables, both private to the signed-in user (row level security):
--   matches        one row per match: what the match list shows
--   match_details  one row per match: what the match page shows
-- The desktop app writes them; the website only reads.

create table if not exists public.matches (
  user_id    uuid   not null default auth.uid() references auth.users (id) on delete cascade,
  id         bigint not null,              -- the match's id in Riftclip on the PC
  started_at bigint not null,              -- unix seconds, for sorting
  summary    jsonb  not null,              -- champion, queue, result, K/D/A, CS, ...
  players    jsonb  not null default '[]', -- both teams, for the match list rows
  updated_at timestamptz not null default now(),
  primary key (user_id, id)
);
create index if not exists matches_by_date on public.matches (user_id, started_at desc);

create table if not exists public.match_details (
  user_id    uuid   not null default auth.uid(),
  id         bigint not null,
  details    jsonb  not null,              -- players, key moments, stats, lane vs par, op.gg links
  updated_at timestamptz not null default now(),
  primary key (user_id, id),
  foreign key (user_id, id) references public.matches (user_id, id) on delete cascade
);

alter table public.matches enable row level security;
alter table public.match_details enable row level security;

-- Each user sees and changes only their own rows.
drop policy if exists "own matches" on public.matches;
create policy "own matches" on public.matches
  for all to authenticated
  using (user_id = (select auth.uid()))
  with check (user_id = (select auth.uid()));

drop policy if exists "own match details" on public.match_details;
create policy "own match details" on public.match_details
  for all to authenticated
  using (user_id = (select auth.uid()))
  with check (user_id = (select auth.uid()));

-- Signed-in users only; nothing for anonymous visitors.
revoke all on public.matches, public.match_details from anon;
grant select, insert, update, delete on public.matches, public.match_details to authenticated;
