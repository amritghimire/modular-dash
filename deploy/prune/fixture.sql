INSERT INTO users(id,email,role,status) VALUES(900001,'prune-admin@example.test','admin','active'),(900002,'prune-reader@example.test','user','active'),(900003,'prune-suspended@example.test','admin','suspended');
INSERT INTO news_items(id,source_key,source_name,title,url,first_seen_at,read_at,cluster_id,thread_id,also_sources)
VALUES
(900001,'fixture','Fixture','expires','https://fixture.test/1',now()-interval '91 days',NULL,NULL,NULL,NULL),
(900002,'fixture','Fixture','saved','https://fixture.test/2',now()-interval '91 days',NULL,NULL,NULL,NULL),
(900003,'fixture','Fixture','read expires','https://fixture.test/3',now()-interval '91 days',now(),NULL,NULL,NULL),
(900004,'fixture','Fixture','recent','https://fixture.test/4',now()-interval '1 day',NULL,900005,NULL,'[{"id":900007}]'),
(900005,'fixture','Fixture','anchor','https://fixture.test/5',now()-interval '91 days',NULL,NULL,900006,NULL),
(900006,'fixture','Fixture','transitive anchor','https://fixture.test/6',now()-interval '91 days',NULL,NULL,NULL,NULL),
(900007,'fixture','Fixture','also retained','https://fixture.test/7',now()-interval '91 days',NULL,NULL,NULL,NULL),
(900008,'fixture','Fixture','old with young publication','https://fixture.test/8',now()-interval '91 days',NULL,NULL,NULL,NULL);
UPDATE news_items SET published_at=now() WHERE id=900008;
INSERT INTO saved_news(user_id,news_item_id) VALUES(900002,900002);
INSERT INTO news_item_reads(user_id,news_item_id) VALUES(900002,900003);
INSERT INTO news_interactions(user_id,news_item_id,feedback) VALUES(900002,900001,1);
INSERT INTO news_article_content(news_item_id,status,plain_text) VALUES(900001,'ready','Archived text with a tab' || chr(9) || 'and newline' || chr(10) || 'अभिलेख');
INSERT INTO news_summaries(news_item_id,content_hash,model,prompt_version,summary) VALUES(900001,'abc','fixture',1,'{"text":"old summary"}');
INSERT INTO historical_data(id,source,data_type,timestamp,value) VALUES
(900001,'MIH','pulse',(date_trunc('day',now())-interval '20 days'+interval '04 hours 00 minutes'),'{"session_date":"2026-01-01","fixture":1}'),
(900002,'MIH','pulse',(date_trunc('day',now())-interval '20 days'+interval '05 hours 00 minutes'),'{"session_date":"2026-01-01","fixture":2}'),
(900003,'MIH','pulse',(date_trunc('day',now())-interval '20 days'+interval '06 hours 00 minutes'),'{"session_date":"2026-01-01","fixture":3}'),
(900004,'MIH','pulse',(date_trunc('day',now())-interval '20 days'+interval '06 hours 00 minutes'),'{"session_date":"2026-01-01","fixture":4}'),
(900005,'OTHER','pulse',(date_trunc('day',now())-interval '20 days'+interval '04 hours 00 minutes'),'{}'),
(900006,'MIH','stock',(date_trunc('day',now())-interval '20 days'+interval '04 hours 00 minutes'),'{}'),
(900007,'MIH','pulse',now()-interval '1 day','{"session_date":"recent"}'),
(900008,'MIH','pulse',(date_trunc('day',now())-interval '20 days'+interval '04 hours 30 minutes'),'{"session_date":"separate-session"}'),
(900009,'MIH','eod',(date_trunc('day',now())-interval '20 days'+interval '04 hours 00 minutes'),'{}'),
(900010,'MIH','eod',(date_trunc('day',now())-interval '20 days'+interval '05 hours 00 minutes'),'{}'),
(900011,'MIH','eod',(date_trunc('day',now())-interval '20 days'+interval '06 hours 00 minutes'),'{}'),
(900012,'MIH','eow',(date_trunc('day',now())-interval '20 days'+interval '04 hours 00 minutes'),'{"session_date":"2026-01-01"}'),
(900013,'MIH','eow',(date_trunc('day',now())-interval '20 days'+interval '06 hours 00 minutes'),'{"session_date":"2026-01-01"}');
