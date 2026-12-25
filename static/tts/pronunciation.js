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
    'main stories':'मुख्य समाचार',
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

// Nepali names in English stories, which eSpeak would read as English words. Written as
// they sound: `aa` is a long a, `a` a short one, `ii` and `uu` are long.
const ENGLISH_NAMES = `
Nepal nepaal|Nepali nepaali|Nepalis nepaaliz|Kathmandu kaathmaandu|Lalitpur lalitpur|Bhaktapur bhaktapur|Kirtipur kirtipur|Patan paatan|Pokhara pokharaa|Chitwan chitwan|Bharatpur bharatpur|Hetauda hetaudaa|Biratnagar biraatnagar|Birgunj birganj|Janakpur janakpur|Janakpurdham janakpurdhaam|Dharan dharaan|Itahari itahari|Butwal butwal|Bhairahawa bhairahawaa|Nepalgunj nepaalganj|Dhangadhi dhangadhi|Mahendranagar mahendranagar|Birendranagar birendranagar|Ghorahi ghoraahi|Tulsipur tulsipur|Damak damak|Birtamod birtaamod|Bardibas bardibaas|Lahan lahaan|Rajbiraj raajbiraaj|Inaruwa inaruwaa|Narayangadh naaraayangadh|Narayangarh naaraayangadh|Muglin muglin|Dhulikhel dhulikhel|Banepa banepaa|Panauti panauti|Khandbari khaandbaari|Dhalkebar dhalkebar|Kalaiya kalaiyaa|Tansen taansen|Jomsom jomsom|Namche naamche|Lukla luklaa|Tikapur tikaapur|Rasuwagadhi rasuwaagadhi|Tatopani taatopaani|Kodari kodaari
Koshi koshi|Madhesh madhesh|Madhes madhes|Madhesi madhesi|Bagmati baagmati|Gandaki gandaki|Lumbini lumbini|Karnali karnaali|Sudurpashchim sudurpaschim|Sudurpaschim sudurpaschim|Terai taraai|Tarai taraai
Taplejung taaplejung|Panchthar paanchthar|Ilam ilaam|Jhapa jhaapaa|Morang morang|Sunsari sunsari|Dhankuta dhankutaa|Terhathum terhathum|Sankhuwasabha sankhuwaasabhaa|Bhojpur bhojpur|Solukhumbu solukhumbu|Okhaldhunga okhaldhungaa|Khotang khotaang|Udayapur udayapur|Udaypur udayapur|Saptari saptari|Siraha siraahaa|Dhanusha dhanushaa|Dhanusa dhanushaa|Mahottari mahottari|Sarlahi sarlaahi|Rautahat rautahat|Bara baaraa|Parsa parsaa|Sindhuli sindhuli|Ramechhap raamechhaap|Dolakha dolakhaa|Sindhupalchok sindhupaalchok|Sindhupalchowk sindhupaalchok|Kavrepalanchok kaabhrepalaanchok|Kavrepalanchowk kaabhrepalaanchok|Kavre kaabhre|Rasuwa rasuwaa|Nuwakot nuwaakot|Dhading dhaading|Makwanpur makwaanpur|Makawanpur makwaanpur|Gorkha gorkhaa|Lamjung lamjung|Tanahun tanahun|Tanahu tanahun|Syangja syaanjaa|Kaski kaaski|Manang manaang|Mustang mustaang|Myagdi myaagdi|Parbat parbat|Baglung baaglung|Nawalpur nawalpur|Nawalparasi nawalparaasi|Gulmi gulmi|Palpa paalpaa|Rupandehi rupandehi|Kapilvastu kapilbastu|Arghakhanchi arghaakhaanchi|Pyuthan pyuthaan|Rolpa rolpaa|Rukum rukum|Dang daang|Banke baanke|Bardiya bardiyaa|Salyan salyaan|Surkhet surkhet|Dailekh dailekh|Jajarkot jaajarkot|Dolpa dolpaa|Jumla jumlaa|Kalikot kaalikot|Mugu mugu|Humla humlaa|Bajura baajuraa|Bajhang bajhaang|Achham achhaam|Doti doti|Kailali kailaali|Kanchanpur kanchanpur|Dadeldhura dadeldhuraa|Baitadi baitadi|Darchula daarchulaa
Trishuli trishuli|Bhotekoshi bhotekoshi|Bhote bhote|Sunkoshi sunkoshi|Kaligandaki kaaligandaki|Budhigandaki budhigandaki|Budhi budhi|Marsyangdi marsyaandi|Mahakali mahaakaali|Rapti raapti|Bheri bheri|Seti seti|Narayani naaraayani|Tamakoshi taamaakoshi|Khola kholaa|Khumbu khumbu|Annapurna annapurna|Machhapuchhre maachhaapuchhre|Dhaulagiri dhaulaagiri|Sagarmatha sagarmaathaa|Rara raaraa|Khaptad khaptad|Muktinath muktinaath|Pashupatinath pashupatinaath|Pashupati pashupati|Triveni tribeni|Siddhababa siddhabaabaa|Prithvi prithwi|Araniko araniko|Arniko araniko
Singha singha|Durbar darbaar|Baluwatar baaluwaataar|Baneshwor baaneshwar|Baneshwar baaneshwar|Maitighar maaitighar|Balaju baalaaju|Kalimati kaalimaati|Kalanki kalanki|Koteshwor koteshwar|Tripureshwor tripureshwar|Teku teku|Tundikhel tundikhel|Khulamanch khulaamanch|Bhrikutimandap bhrikutimandap|Dashrath dasharath|Dasharath dasharath|Tribhuvan tribhuwan|Basantapur basantapur|Thamel thamel|Chabahil chaabahil|Gokarna gokarna|Boudha bauddha|Swayambhu swayambhu|Suryabinayak suryabinaayak|Godawari godaawari|Chandragiri chandraagiri|Budhanilkantha budhaanilkantha|Tokha tokhaa
Balendra baalendra|Balen baalen|Shah shaah|Sah saah|Shahi shaahi|Sher sher|Bahadur bahaadur|Deuba deubaa|Arzu aarju|Pushpa pushpa|Kamal kamal|Dahal daahaal|Prachanda prachanda|Sharma sharmaa|Oli oli|Rabi rabi|Ravi rabi|Lamichhane laamichhaane|Swarnim swarnim|Swornim swarnim|Wagle waagle|Sushila sushilaa|Karki kaarki|Gagan gagan|Thapa thaapaa|Bishwa bishwa|Prakash prakaash|Madhav maadhab|Baburam baaburaam|Bhattarai bhattaraai|Nath naath|Khanal khanaal|Rajendra raajendra|Lingden lingden|Upendra upendra|Yadav yaadab|Mahantha mahantha|Mahanth mahantha|Thakur thaakur|Paudel paudel|Poudel paudel|Paudyal paudyaal|Poudyal paudyaal|Ram raam|Chandra chandra|Ramchandra raamchandra|Bidya bidyaa|Bidhya bidyaa|Devi debi|Bhandari bhandaari|Girija girijaa|Prasad prasaad|Koirala koiraalaa|Shekhar shekhar|Shashank shashaank|Gyanendra gyaanendra|Birendra birendra|Mahendra mahendra|Paras paaras|Kulman kulmaan|Ghising ghising|Durga durgaa|Prasai prasaai|Sumana sumanaa|Shrestha shrestha|Sobita sobitaa|Gautam gautam|Rekha rekhaa|Barshaman barshamaan|Pun pun|Janardan janaardan|Agni agni|Kharel kharel|Ramesh ramesh|Lekhak lekhak|Bimalendra bimalendra|Nidhi nidhi|Narayan naaraayan|Kaji kaaji|Ishwar ishwar|Pokharel pokhrel|Pokhrel pokhrel|Shankar shankar|Bishnu bishnu|Vishnu bishnu|Pradeep pradiip|Pradip pradiip|Gyawali gyawaali|Rayamajhi raayamaajhi|Hikmat hikmat
Aryal aryaal|Adhikari adhikaari|Acharya aachaarya|Pandey paande|Pant panta|Panta panta|Joshi joshi|Bhatta bhatta|Bhatt bhatta|Regmi regmi|Rijal rijaal|Sapkota saapkotaa|Khatiwada khatiwadaa|Dhakal dhakaal|Timilsina timilsinaa|Subedi subedi|Ghimire ghimire|Neupane nyaupaane|Lamsal lamsaal|Parajuli paraajuli|Kafle kaafle|Baral baraal|Bhusal bhusaal|Sigdel sigdel|Devkota debkotaa|Upadhyay upaadhyaay|Upadhyaya upaadhyaay|Mainali mainaali|Dhital dhitaal|Dhungana dhungaanaa|Dhungel dhungel|Gajurel gajurel|Bhurtel bhurtel|Burlakoti burlaakoti|Pathak paathak|Mishra mishra|Tiwari tiwaari|Jha jhaa|Mahat mahat|Khadka khadkaa|Basnet basnet|Bista bista|Bohara boharaa|Rawal raawal|Rawat raawat|Kunwar kunwar|Rana raanaa|Chand chanda|Chhetri chhetri|Thakuri thakuri|Malla malla|Saud saaud|Budha budhaa|Budhathoki budhaathoki|Dangi daangi|Mahara maharaa|Giri giri|Puri puri|Gurung gurung|Magar magar|Tamang taamaang|Rai raai|Limbu limbu|Sherpa sherpaa|Angdembe aangdembe|Tharu thaaru|Chaudhary chaudhari|Mahato mahato|Mahto mahato|Newar newaar|Dangol dangol|Maharjan maharjan|Tuladhar tulaadhar|Pradhan pradhaan|Amatya amaatya|Manandhar maanandhar|Jyapu jyaapu|Pariyar pariyaar|Sunar sunaar|Sahani sahani|Mandal mandal|Lama laamaa|Moktan moktaan|Singh sing|Kumar kumaar|Kumari kumaari
Rabindra rabindra|Surendra surendra|Govinda gobinda|Shishir shishir|Deepak diipak|Vikram bikram|Bikram bikram|Cholendra cholendra|Krishna krishna|Ramhari raamhari|Sunil suniil|Rohit rohit|Khagendra khagendra|Saroj saroj|Ganesh ganesh|Janaki jaanaki|Bir biir|Gita giitaa|Geeta giitaa|Sita siitaa|Santosh santosh|Bikas bikaas|Bikash bikaas|Hari hari|Manoj manoj|Ranju ranju|Sushil sushiil|Kushal kushal|Nisha nishaa|Sandeep sandiip|Shamsher shamsher|Shumsher shamsher|Mohan mohan|Rajan raajan|Sunita sunitaa|Arun arun|Narendra narendra|Madan madan|Mahesh mahesh|Umesh umesh|Abhishek abhishek|Surya surya|Kiran kiran|Mukesh mukesh|Dhirendra dhirendra|Gopal gopaal|Laxmi lakshmi|Lakshmi lakshmi|Laxman lakshman|Binod binod|Biraj biraaj|Santoshi santoshi|Asmita asmitaa|Jyoti jyoti|Kabindra kabindra|Sagar saagar|Sitaram siitaaraam|Ashok ashok|Dipendra dipendra|Raju raaju|Rajesh raajesh|Rajani rajani|Bhupendra bhupendra|Indra indra|Keshav keshab|Lalit lalit|Jagadish jagadiish|Bhuwan bhuwan|Bhim bhiim|Lal laal|Maya maayaa|Anil anil|Suresh suresh|Dinesh dinesh|Naresh naresh|Buddha buddha|Siddhartha siddhaartha|Shiva shiba
Rastra raastra|Rastriya raastriya|Swatantra swatantra|Prajatantra prajaatantra|Janata janataa|Samajbadi samaajbaadi|Samajwadi samaajbaadi|Janamat janamat|Nagarik naagarik|Loktantrik loktaantrik|Sabha sabhaa|Sangh sangha|Manch mancha|Laghubitta laghubitta|Bittiya bittiya|Sanstha sansthaa|Sewa sewaa|Urja urjaa|Abhiyan abhiyaan|Gorkhapatra gorkhaapatra|Kantipur kaantipur|Setopati setopaati|Ratopati raatopaati|Nabil nabil|Sanima saanimaa|Prabhu prabhu|Dalit dalit|Dalits dalits|Sambat sambat
Baisakh baisaakh|Baishakh baisaakh|Jestha jeth|Jeth jeth|Asar asaar|Ashad asaar|Ashadh asaar|Shrawan saaun|Saun saaun|Bhadra bhadau|Bhadau bhadau|Ashoj asoj|Asoj asoj|Kartik kaartik|Mangsir mansir|Poush pus|Magh maagh|Falgun faagun|Fagun faagun|Phagun faagun|Chait chait|Chaitra chait
Dashain dasai|Tihar tihaar|Chhath chhath|Teej tiij|Holi holi|Lhosar losaar|Losar losaar|Jatra jaatraa|Purnima purnimaa|Panchami panchami|Yomari yomari|Udhauli udhauli|Ubhauli ubhauli|Puja pujaa|lakh laakh|lakhs laakh|bigha bighaa|ropani ropani|dalit dalit`;
const SOUNDS = {
    aa:'aː', ii:'iː', uu:'uː', ai:'ɛː', au:'ɔː', a:'ʌ', e:'eː', i:'ɪ', o:'oː', u:'u',
    chh:'cʰ', ch:'c', sh:'ʃ', kh:'kʰ', gh:'ɡʰ', jh:'ɟʰ', th:'tʰ', dh:'dʰ', bh:'bʰ', f:'pʰ', g:'ɡ', j:'ɟ', r:'ɾ', y:'j',
};
function nameSounds(spoken) {
    const parts = spoken.replace(/(?<!a)([iu])$/, '$1$1').replace(/([bdlnt])\1/g, '$1').replace(/n(?=[gk])/g, 'ŋ').replace(/ŋg(?![aeiouhlrwy])/, 'ŋ')
        .match(/aa|ii|uu|ai|au|chh|[cskgjtdb]h|./g);
    const vowel = part => /^[aeiou]/.test(part || 'a');
    // Stress the first vowel before a cluster like "nd" or "mb", else the first long one, else the first.
    const cluster = parts.findIndex((part, i) => vowel(part) && /^[nmŋ]$/.test(parts[i + 1]) && !vowel(parts[i + 2]));
    const long = parts.findIndex((part, i) => /^(aa|ii|uu|ai|au|e|o)$/.test(part) && i < parts.length - 1);
    const stress = cluster >= 0 ? cluster : long >= 0 ? long : parts.findIndex(vowel);
    return parts.map((part, i) => i === stress ? 'ˈ' + SOUNDS[part] : part === 'a' ? 'ə' : SOUNDS[part] || part).join('');
}
const englishNames = new Map(ENGLISH_NAMES.trim().split(/[|\n]/).map(pair => pair.split(' ')).map(([name, spoken]) => [name, nameSounds(spoken)]));
// The worker passes whatever is inside [[ ]] to the voice as sounds.
export const englishSpeechText = text => text.replace(/\p{L}+/gu, word => englishNames.has(word) ? '[[' + englishNames.get(word) + ']]' : word);
