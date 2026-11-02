// Speech-only labels. Keep the displayed article and saved text unchanged.
export const NEPALI_SECTION_LABELS = {
    'disasters and weather':'विपद् तथा मौसम',
    'sports':'खेलकुद',
    'health':'स्वास्थ्य',
    'education':'शिक्षा',
    'agriculture':'कृषि',
    'crime and courts':'अपराध तथा अदालत',
    'technology and ai':'प्रविधि तथा कृत्रिम बुद्धिमत्ता',
    'business and markets':'व्यापार तथा बजार',
    'energy and infrastructure':'ऊर्जा तथा पूर्वाधार',
    'science and environment':'विज्ञान तथा वातावरण',
    'culture and entertainment':'संस्कृति तथा मनोरञ्जन',
    'travel and tourism':'यात्रा तथा पर्यटन',
    'world and diplomacy':'विश्व तथा कूटनीति',
    'politics and government':'राजनीति तथा सरकार',
    'society and public service':'सामाजिक तथा सर्वसाधारण सुबिधा',
    'society and public services':'सामाजिक तथा सर्वसाधारण सुबिधा',
    'lifestyle and relationships':'जीवनशैली तथा सम्बन्ध',
    'needs classification':'वर्गीकरण गर्न बाँकी',
};
const SOURCES = [
    ['English OnlineKhabar','अङ्ग्रेजी अनलाईनखबर'], ['English Ratopati','अङ्ग्रेजी रातोपाटी'],
    ['Online Khabar','अनलाईनखबर'], ['onlinekhabar','अनलाईनखबर'],
    ['Artha Sarokar','अर्थ सरोकार'], ['BBC Nepali','बीबीसी नेपाली'],
    ['Gorkhapatra','गोरखापत्र'], ['Setopati','सेतोपाटी'], ['Merolagani','मेरोलगानी'], ['Nepali Paisa','नेपाली पैसा'], ['Artha Kendra','अर्थ केन्द्र'], ['ShareSansar','शेयरसंसार'], ['Bizpati','बिजपाटी'], ['Clickmandu','क्लिकमाण्डू'], ['eKantipur','ई कान्तिपुर'],
    ['Naya Patrika','नयाँ पत्रिका'], ['Nepal Government','नेपाल सरकार'],
    ['Sidhakura','सिधाकुरा'], ['Ratopati','रातोपाटी'], ['Shilapatra','शिलापत्र'],
    ['Parliament Bills (HoR)','प्रतिनिधि सभाका विधेयक'], ['Parliament Bills (NA)','राष्ट्रिय सभाका विधेयक'],
    ['Parliament (HoR)','प्रतिनिधि सभा'], ['Tech Pana','टेकपाना'],
    ['Hacker News','ह्याकर न्युज'], ['BBC World','बीबीसी विश्व'], ['Guardian Tech','गार्डियन प्रविधि'],
    ['The Guardian Business','गार्डियन व्यापार'], ['The Guardian','द गार्डियन'], ['MacRumors','म्याक रुमर्स'],
    ['The Kathmandu Post','द काठमाडौँ पोस्ट'], ['Khabarhub','खबरहब'], ['Annapurna Express','अन्नपूर्ण एक्सप्रेस'],
    ['The Rising Nepal','द राइजिङ नेपाल'], ['Nagarik News','नागरिक न्युज'], ['Annapurna Post','अन्नपूर्ण पोस्ट'],
    ['Baahrakhari','बाह्रखरी'], ['Lokaantar','लोकान्तर'], ['Himal Press','हिमाल प्रेस'],
    ['Nepal Khabar','नेपाल खबर'], ['Desh Sanchar','देश सञ्चार'], ['Thaha Khabar','थाहा खबर'],
    ['Image Khabar','इमेज खबर'], ['Bizmandu','बिजमान्डु'], ['BBC Business','बीबीसी व्यापार'],
    ['CNBC','सी एन बी सी'], ['MarketWatch','मार्केट वाच'], ['NPR Business','एन पी आर व्यापार'],
    ['Al Jazeera','अल जजिरा'], ['Deutsche Welle','डोइचे भेले'], ['France 24','फ्रान्स चौबीस'],
    ['NPR World','एन पी आर विश्व'], ['MIT Technology Review','एम आई टी टेक्नोलोजी रिभ्यु'],
    ['IEEE Spectrum','आई ट्रिपल ई स्पेक्ट्रम'], ['Ars Technica','आर्स टेक्निका'],
    ['Rest of World','रेस्ट अफ वर्ल्ड'], ['The Verge','द भर्ज'], ['Wired','वायर्ड'],
];
const escape = text => text.replace(/[.*+?^${}()|[\]\\]/g,'\\$&');
const replacements = SOURCES.sort((a,b)=>b[0].length-a[0].length).map(([name, spoken]) => [
    new RegExp('(^|[^\\p{L}\\p{N}_])(' + name.split(/\s+/).map(escape).join('\\s+') + ')(?=$|[^\\p{L}\\p{N}_])','giu'), spoken,
]);
export function nepaliSpeechText(text, kind) {
    if (kind === 'section') {
        const key = text.trim().toLowerCase().replace(/&/g,'and').replace(/\s+/g,' ');
        return NEPALI_SECTION_LABELS[key] || text;
    }
    for (const [pattern, spoken] of replacements) text = text.replace(pattern, (_match, prefix) => prefix + spoken);
    return text;
}
