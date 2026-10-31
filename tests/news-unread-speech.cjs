// The listening queue in static/listen.js: what it reads, in what order, in which batches.
const assert = require('node:assert/strict');
const path = require('node:path');
const listen = require(path.resolve(__dirname, '../static/listen.js'));
const json = data => ({ok: true, json: async () => data});
(async () => {
    const requests = [];
    const respond = async url => {
        const parsed = new URL(url, 'http://test');
        requests.push(parsed);
        assert.equal(parsed.searchParams.get('status'), 'unread');
        assert.equal(parsed.searchParams.get('sort'), 'top');
        assert.equal(parsed.searchParams.get('window'), '30d');
        if (parsed.pathname.endsWith('/topics')) return json({topics: [{key: 'economy', label: 'Economy'}, {key: 'sports', label: 'Sports'}]});
        const section = parsed.searchParams.get('section');
        assert.equal(parsed.searchParams.get('offset'), '0');
        assert.equal(parsed.searchParams.get('limit'), '20');
        if (section === 'economy') return json({items: [
            {id: 1, source_name: 'A', title: 'Highest ranked', excerpt: 'First'},
            {id: 1, title: 'Duplicate'},
            {id: 2, source_key: 'B', title: 'Lower ranked', excerpt: 'Second'},
            {id: 4, source_name: 'Nepali Source', title: 'नेपालको आर्थिक समाचार', excerpt: 'आज आर्थिक विकास र स्वास्थ्यबारे मुख्य समाचार।'},
        ]});
        assert.equal(section, 'sports');
        return json({items: [{id: 3, source_name: 'नेपाली स्रोत', title: 'खेल समाचार', excerpt: 'नेपालको खेल।'}]});
    };
    const {texts, stories} = await listen.collect(respond, undefined, 'both');
    assert.deepEqual(texts, [
        {text: 'Economy', language: 'ne', kind: 'section'},
        {storyId: 4, text: 'Nepali Source. नेपालको आर्थिक समाचार. आज आर्थिक विकास र स्वास्थ्यबारे मुख्य समाचार।', language: 'ne'},
        {text: 'Sports', language: 'ne', kind: 'section'},
        {storyId: 3, text: 'नेपाली स्रोत. खेल समाचार. नेपालको खेल।', language: 'ne'},
        {text: 'Economy', language: 'en', kind: 'section'},
        {storyId: 1, text: 'A. Highest ranked. First', language: 'en'},
        {storyId: 2, text: 'B. Lower ranked. Second', language: 'en'},
    ]);
    assert.deepEqual(stories.map(s => s.id), [4, 3, 1, 2]);
    assert.equal(requests.length, 3);

    // Only the chosen language, with the Brief read first.
    const english = await listen.collect(respond, undefined, 'en', [{id: 'brief', title: 'Daily Brief', text: 'Tonight in brief.'}]);
    assert.deepEqual(english.stories.map(s => s.id), ['brief', 1, 2]);
    assert.equal(english.texts[0].storyId, 'brief');

    // Batches of twenty, each with a running time of at least a minute.
    const many = Array.from({length: 45}, (_, i) => ({id: i, title: 'Story ' + i, section: i < 30 ? 'Politics' : 'Sports', chars: 840}));
    const batches = listen.batches(many, 1);
    assert.deepEqual(batches.map(b => [b.start, b.end]), [[1, 20], [21, 40], [41, 45]]);
    assert.equal(batches[0].minutes, 20);
    assert.deepEqual(batches[1].sections, ['Politics', 'Sports']);
    assert.equal(listen.batches([{id: 1, chars: 10, section: ''}], 1)[0].minutes, 1);
    assert.equal(listen.minutesLabel(3), 'about 3 min');

    // Resume starts at the saved story and keeps its section heading.
    assert.deepEqual(listen.from(texts, 2), [{text: 'Sports', language: 'ne', kind: 'section'}, ...texts.slice(3)]);
    assert.deepEqual(listen.from(texts, 4), [texts[4], texts[6]]);
    assert.deepEqual(listen.from(texts, 9), []);

    // Recent listening: stories after the last listen, else the last 24 hours.
    const seen = [];
    await listen.collect(async url => { seen.push(new URL(url, 'http://test')); return json({topics: []}); }, undefined, 'both', [], '2026-10-31T06:00:00.000Z');
    assert.equal(seen[0].searchParams.get('from'), '2026-10-31T06:00:00.000Z');
    const now = Date.parse('2026-10-31T12:00:00Z');
    assert.equal(listen.recentStart('2026-10-31T06:00:00Z', now), '2026-10-31T06:00:00.000Z');
    assert.equal(listen.recentStart(null, now), '2026-10-30T12:00:00.000Z');
    assert.equal(listen.recentStart('2026-08-01T00:00:00Z', now), '2026-10-30T12:00:00.000Z', 'a listen over 30 days ago falls back to a day');

    // A failed section request fails the whole queue instead of reading half of it.
    await assert.rejects(listen.collect(async url => (url.includes('/topics') ? json({topics: [{key: 'economy'}]}) : {ok: false})));
    assert.deepEqual((await listen.collect(async () => json({topics: []}))).stories, []);
    console.log('Unread queue grouping, language choice, Brief intro, batches with running time, resume slicing, failure and empty state passed.');
})().catch(error => { console.error(error); process.exitCode = 1; });
