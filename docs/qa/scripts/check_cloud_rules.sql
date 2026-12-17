-- QA check: do the cloud's own safety rules hold, even for someone with full access?
--
-- Run in the Supabase dashboard: SQL Editor -> New query -> paste this whole file -> Run.
-- Use the TEST project. It needs at least one synced sale and one item to test against.
--
-- It tries things that must be refused (deleting a sale, editing a sale line, and so on)
-- and shows a table of PASS / FAIL / SKIP. Every attempt is undone on the spot, so the
-- project's data is left exactly as it was.

drop table if exists pg_temp.qa_results;
create temp table qa_results (id text, result text, what text);

do $$
declare
  v_id     text;
  v_before text;
  v_after  text;
  v_n      bigint;
  v_seq0   bigint;
  v_seq1   bigint;
begin
  -- R01-R02: nothing can be deleted.
  select id into v_id from sales limit 1;
  if v_id is null then
    insert into qa_results values ('R01', 'SKIP', 'No sales in this project yet');
  else
    begin
      delete from sales where id = v_id;
      raise exception 'qa_not_refused';
    exception when others then
      insert into qa_results values ('R01',
        case when sqlerrm = 'qa_not_refused' then 'FAIL' else 'PASS' end, 'A sale cannot be deleted');
    end;
  end if;

  select id into v_id from items limit 1;
  if v_id is null then
    insert into qa_results values ('R02', 'SKIP', 'No items in this project yet');
  else
    begin
      delete from items where id = v_id;
      raise exception 'qa_not_refused';
    exception when others then
      insert into qa_results values ('R02',
        case when sqlerrm = 'qa_not_refused' then 'FAIL' else 'PASS' end, 'An item cannot be deleted');
    end;
  end if;

  -- R03-R05: permanent records cannot be edited.
  select id into v_id from sale_lines limit 1;
  if v_id is null then
    insert into qa_results values ('R03', 'SKIP', 'No sale lines yet');
  else
    begin
      update sale_lines set quantity = quantity + 1 where id = v_id;
      raise exception 'qa_not_refused';
    exception when others then
      insert into qa_results values ('R03',
        case when sqlerrm = 'qa_not_refused' then 'FAIL' else 'PASS' end, 'A sale line cannot be edited');
    end;
  end if;

  select id into v_id from stock_movements limit 1;
  if v_id is null then
    insert into qa_results values ('R04', 'SKIP', 'No stock changes yet');
  else
    begin
      update stock_movements set quantity_change = quantity_change + 1 where id = v_id;
      raise exception 'qa_not_refused';
    exception when others then
      insert into qa_results values ('R04',
        case when sqlerrm = 'qa_not_refused' then 'FAIL' else 'PASS' end, 'A stock change cannot be edited');
    end;
  end if;

  select id into v_id from audit_log limit 1;
  if v_id is null then
    insert into qa_results values ('R05', 'SKIP', 'No activity log rows yet');
  else
    begin
      update audit_log set details = 'tampered' where id = v_id;
      raise exception 'qa_not_refused';
    exception when others then
      insert into qa_results values ('R05',
        case when sqlerrm = 'qa_not_refused' then 'FAIL' else 'PASS' end, 'The activity log cannot be edited');
    end;
  end if;

  -- R06-R07: a sale can only change by being voided, and cannot be un-voided.
  select id into v_id from sales limit 1;
  if v_id is null then
    insert into qa_results values ('R06', 'SKIP', 'No sales yet');
  else
    begin
      update sales set total_centavos = total_centavos + 100 where id = v_id;
      raise exception 'qa_not_refused';
    exception when others then
      insert into qa_results values ('R06',
        case when sqlerrm = 'qa_not_refused' then 'FAIL' else 'PASS' end, 'A sale''s amounts cannot be changed');
    end;
  end if;

  select id into v_id from sales where status = 'voided' limit 1;
  if v_id is null then
    insert into qa_results values ('R07', 'SKIP', 'No voided sale yet (void one in the app, sync, run again)');
  else
    begin
      update sales set status = 'completed' where id = v_id;
      raise exception 'qa_not_refused';
    exception when others then
      insert into qa_results values ('R07',
        case when sqlerrm = 'qa_not_refused' then 'FAIL' else 'PASS' end, 'A voided sale cannot be un-voided');
    end;
  end if;

  -- R08: an older copy of an item cannot overwrite a newer one.
  -- R09: the server stamps every change with a new, higher order number.
  select id, name, server_seq into v_id, v_before, v_seq0 from items limit 1;
  if v_id is null then
    insert into qa_results values ('R08', 'SKIP', 'No items yet');
    insert into qa_results values ('R09', 'SKIP', 'No items yet');
  else
    begin
      update items set name = 'QA OLD COPY', version = version - 1 where id = v_id;
      select name into v_after from items where id = v_id;
      raise exception 'qa_undo';
    exception when others then
      insert into qa_results values ('R08',
        case when sqlerrm = 'qa_undo' and v_after = v_before then 'PASS' else 'FAIL' end,
        'An older copy of an item does not overwrite the newer one');
    end;
    begin
      update items set name = name where id = v_id;
      select server_seq into v_seq1 from items where id = v_id;
      raise exception 'qa_undo';
    exception when others then
      insert into qa_results values ('R09',
        case when sqlerrm = 'qa_undo' and v_seq1 > v_seq0 then 'PASS' else 'FAIL' end,
        'The server gives each change a new, higher order number');
    end;
  end if;

  -- R10: every table is locked to its store.
  select count(*) into v_n from pg_tables
   where schemaname = 'public' and rowsecurity = false
     and tablename in ('stores','devices','users','items','item_images','sales',
                       'sale_lines','stock_movements',
                       'audit_log','device_sessions','store_members','daily_snapshots');
  insert into qa_results values ('R10', case when v_n = 0 then 'PASS' else 'FAIL' end,
    'Row-level security is switched on for every table');

  -- R11: the nightly snapshot is scheduled for 11:55 pm Philippine time.
  select count(*) into v_n from cron.job
   where jobname = 'storepos-daily-snapshot' and schedule = '55 15 * * *' and active;
  insert into qa_results values ('R11', case when v_n = 1 then 'PASS' else 'FAIL' end,
    'The nightly snapshot job is scheduled');

  -- R12: the snapshot job itself runs without an error (then undone).
  begin
    perform take_daily_snapshot();
    select count(*) into v_n from daily_snapshots
     where snapshot_date = (now() at time zone 'Asia/Manila')::date;
    raise exception 'qa_undo';
  exception when others then
    insert into qa_results values ('R12',
      case when sqlerrm = 'qa_undo' and v_n >= 1 then 'PASS'
           when sqlerrm = 'qa_undo' then 'SKIP' else 'FAIL' end,
      case when sqlerrm = 'qa_undo' then 'The snapshot job runs and saves today''s copy'
           else 'The snapshot job failed: ' || sqlerrm end);
  end;

  -- R13: PIN hashes never go into a snapshot.
  select count(*) into v_n from daily_snapshots where users::text like '%pin_hash%';
  insert into qa_results values ('R13', case when v_n = 0 then 'PASS' else 'FAIL' end,
    'Snapshots do not contain PIN hashes');
end $$;

select id, result, what from qa_results order by id;
