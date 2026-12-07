-- Clips for the online history: run once in the Supabase SQL editor (after
-- schema.sql). Safe to run again.
--
-- A row per clip that is online, and a private storage bucket "clips" for
-- the 720p60 web copies and their thumbnails, at <user id>/<clip id>.mp4 and
-- .jpg. Only the signed-in owner can see, add, change or remove either.

create table if not exists public.clips (
  user_id    uuid   not null default auth.uid() references auth.users on delete cascade,
  id         bigint not null,
  match_id   bigint,
  created_at bigint not null,          -- unix seconds the clip was made
  info       jsonb  not null,          -- title, start, end, favorite, video and thumb paths, bytes
  updated_at timestamptz not null default now(),
  primary key (user_id, id)
);
create index if not exists clips_by_time on public.clips (user_id, created_at desc);
create index if not exists clips_by_match on public.clips (user_id, match_id);

alter table public.clips enable row level security;
drop policy if exists "own clips" on public.clips;
create policy "own clips" on public.clips for all to authenticated
  using (user_id = (select auth.uid())) with check (user_id = (select auth.uid()));
revoke all on public.clips from anon;
grant select, insert, update, delete on public.clips to authenticated;

-- The bucket: private, videos and thumbnails only, at most 50 MB a file.
insert into storage.buckets (id, name, public, file_size_limit, allowed_mime_types)
values ('clips', 'clips', false, 52428800, array['video/mp4', 'image/jpeg'])
on conflict (id) do update set public = false, file_size_limit = excluded.file_size_limit, allowed_mime_types = excluded.allowed_mime_types;

-- Files live in a folder named after their owner's user id.
drop policy if exists "own clip files: read" on storage.objects;
drop policy if exists "own clip files: add" on storage.objects;
drop policy if exists "own clip files: replace" on storage.objects;
drop policy if exists "own clip files: remove" on storage.objects;
create policy "own clip files: read" on storage.objects for select to authenticated
  using (bucket_id = 'clips' and (storage.foldername(name))[1] = (select auth.uid())::text);
create policy "own clip files: add" on storage.objects for insert to authenticated
  with check (bucket_id = 'clips' and (storage.foldername(name))[1] = (select auth.uid())::text);
create policy "own clip files: replace" on storage.objects for update to authenticated
  using (bucket_id = 'clips' and (storage.foldername(name))[1] = (select auth.uid())::text)
  with check (bucket_id = 'clips' and (storage.foldername(name))[1] = (select auth.uid())::text);
create policy "own clip files: remove" on storage.objects for delete to authenticated
  using (bucket_id = 'clips' and (storage.foldername(name))[1] = (select auth.uid())::text);
