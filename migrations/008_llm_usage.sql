CREATE TABLE IF NOT EXISTS llm_usage (
    day DATE NOT NULL,
    grp TEXT NOT NULL,
    calls INTEGER NOT NULL DEFAULT 0,
    prompt_chars BIGINT NOT NULL DEFAULT 0,
    PRIMARY KEY (day, grp)
);
