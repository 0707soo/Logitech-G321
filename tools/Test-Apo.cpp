// User-mode COM host. Reads live MMDevice properties and formats; never opens a render stream.
#include <windows.h>
#include <mmdeviceapi.h>
#include <audioclient.h>
#include <audioenginebaseapo.h>
#include <propsys.h>
#include <propvarutil.h>
#include <wrl.h>
#include <algorithm>
#include <chrono>
#include <psapi.h>
#include <cmath>
#include <cstdio>
#include <vector>
#include <stdexcept>
#include <string>
using namespace Microsoft::WRL;
static const GUID clsid = {0xd22c0b6a,0xcbaa,0x4e95,{0xab,0x97,0x11,0x32,0xa4,0x64,0xb4,0x91}};
static const GUID clsid11={0x397317f1,0x6af3,0x4d20,{0x86,0xe7,0xd5,0x29,0x03,0xc6,0x0b,0x1a}};
static void check(HRESULT hr) { if(FAILED(hr)) throw hr; }

// Only the uncompressed-format negotiation is exercised by this host.
class Format final : public RuntimeClass<RuntimeClassFlags<ClassicCom>,IAudioMediaType> {
public:
    UNCOMPRESSEDAUDIOFORMAT value{};
    HRESULT STDMETHODCALLTYPE IsCompressedFormat(BOOL* v) override {*v=FALSE; return S_OK;}
    HRESULT STDMETHODCALLTYPE IsEqual(IAudioMediaType*,DWORD*) override {return E_NOTIMPL;}
    const WAVEFORMATEX* STDMETHODCALLTYPE GetAudioFormat() override {return nullptr;}
    HRESULT STDMETHODCALLTYPE GetUncompressedAudioFormat(UNCOMPRESSEDAUDIOFORMAT* v) override {*v=value;return S_OK;}
};

static void memory(const char* stage) {
    PROCESS_MEMORY_COUNTERS_EX m{};
    if (!GetProcessMemoryInfo(GetCurrentProcess(), reinterpret_cast<PROCESS_MEMORY_COUNTERS*>(&m), sizeof(m)))
        throw HRESULT_FROM_WIN32(GetLastError());
    printf("memory %s working_set=%llu private_bytes=%llu\n", stage,
           static_cast<unsigned long long>(m.WorkingSetSize), static_cast<unsigned long long>(m.PrivateUsage));
}

static unsigned long long cpu_ticks(bool thread) {
    FILETIME created, exited, kernel, user;
    BOOL ok = thread ? GetThreadTimes(GetCurrentThread(), &created, &exited, &kernel, &user)
                     : GetProcessTimes(GetCurrentProcess(), &created, &exited, &kernel, &user);
    if (!ok) throw HRESULT_FROM_WIN32(GetLastError());
    auto ticks=[](FILETIME t){return (static_cast<unsigned long long>(t.dwHighDateTime)<<32)|t.dwLowDateTime;};
    return ticks(kernel) + ticks(user);
}

// Every case supplies a fresh target store; user PID 3 values never become fixtures.
enum Variant : unsigned {
    LegacyEq, LegacyBypass, StoredEq, StoredBypass, BrokenJson, WrongType, TenPeaks
};

static void benchmark(IAudioProcessingObjectRT* rt, unsigned frames, double rate,
                      std::vector<float>& in, std::vector<float>& out, unsigned variant) {
    using Clock=std::chrono::steady_clock;
    APO_CONNECTION_PROPERTY src{}, dst{};
    src.pBuffer=reinterpret_cast<UINT_PTR>(in.data());
    dst.pBuffer=reinterpret_cast<UINT_PTR>(out.data());
    src.u32ValidFrameCount=frames;
    src.u32BufferFlags=BUFFER_VALID;
    src.u32Signature=dst.u32Signature=APO_CONNECTION_PROPERTY_SIGNATURE;
    APO_CONNECTION_PROPERTY *ip=&src,*op=&dst;
    constexpr unsigned batch=512;
    auto run=[&]{for(unsigned j=0;j<batch;j++) rt->APOProcess(1,&ip,1,&op);};
    run();
    if(variant==LegacyEq){
        memory("locked_clarity");
        auto start=Clock::now();
        auto idle=cpu_ticks(false);
        Sleep(10000);
        printf("host idle seconds=%.3f process_cpu_ms=%.3f\n",
               std::chrono::duration<double>(Clock::now()-start).count(),(cpu_ticks(false)-idle)*0.0001);
    }
    std::vector<double> batches;
    auto start=Clock::now();
    auto cpu=cpu_ticks(true);
    double total_us=0;
    do{
        auto t=Clock::now();
        run();
        double us=std::chrono::duration<double,std::micro>(Clock::now()-t).count();
        batches.push_back(us/batch);
        total_us+=us;
    }while(Clock::now()-start<std::chrono::seconds(2));
    auto cpu_us=(cpu_ticks(true)-cpu)*0.1;
    auto calls=batches.size()*batch;
    std::sort(batches.begin(),batches.end());
    const double budget_us=frames/rate*1e6;
    printf("bench %s calls=%zu frames=%u mean_us=%.4f p95_batch_us=%.4f wall_budget_pct=%.5f thread_cpu_budget_pct=%.5f\n",
           variant==LegacyEq?"clarity5":(variant==LegacyBypass?"bypass":"peak10"), calls,frames,total_us/calls,
           batches[static_cast<size_t>(std::ceil(0.95*batches.size()))-1],100*total_us/calls/budget_us,100*cpu_us/calls/budget_us);
}
static void measure(IAudioProcessingObject* effect, IMMDevice* device, bool bypass, double expectedDb, bool perf, unsigned variant) {
    ComPtr<IAudioClient> client;
    check(device->Activate(__uuidof(IAudioClient),CLSCTX_ALL,nullptr,&client));
    WAVEFORMATEX* mix=nullptr;
    check(client->GetMixFormat(&mix));
    auto media=Make<Format>();
    auto& fmt=media->value;
    fmt.guidFormatType=KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
    fmt.dwSamplesPerFrame=mix->nChannels;
    fmt.fFramesPerSecond=static_cast<float>(mix->nSamplesPerSec);
    fmt.dwBytesPerSampleContainer=4;
    fmt.dwValidBitsPerSample=32;
    if (mix->wFormatTag==WAVE_FORMAT_EXTENSIBLE && mix->cbSize>=22)
        fmt.dwChannelMask=reinterpret_cast<WAVEFORMATEXTENSIBLE*>(mix)->dwChannelMask;
    CoTaskMemFree(mix);
    ComPtr<IAudioProcessingObjectConfiguration> config;
    ComPtr<IAudioProcessingObjectRT> rt;
    check(effect->QueryInterface(IID_PPV_ARGS(&config)));
    check(effect->QueryInterface(IID_PPV_ARGS(&rt)));
    constexpr unsigned frames=256;
    APO_CONNECTION_DESCRIPTOR desc{};
    desc.u32MaxFrameCount=frames;
    desc.pFormat=media.Get();
    desc.u32Signature=APO_CONNECTION_DESCRIPTOR_SIGNATURE;
    APO_CONNECTION_DESCRIPTOR* descriptors[]={&desc};
    check(config->LockForProcess(1,descriptors,1,descriptors));
    std::vector<float> in(frames*fmt.dwSamplesPerFrame),out(in.size());
    double pin=0,pout=0;
    for(unsigned block=0;block<80;block++){
        for(unsigned f=0;f<frames;f++){
            float v=static_cast<float>(0.02*sin(2*3.141592653589793*250*(frames*block+f)/fmt.fFramesPerSecond));
            for(unsigned c=0;c<fmt.dwSamplesPerFrame;c++)in[f*fmt.dwSamplesPerFrame+c]=v;
        }
        APO_CONNECTION_PROPERTY src{},dst{};
        src.pBuffer=reinterpret_cast<UINT_PTR>(in.data());
        dst.pBuffer=reinterpret_cast<UINT_PTR>(out.data());
        src.u32ValidFrameCount=frames; src.u32BufferFlags=BUFFER_VALID;
        src.u32Signature=dst.u32Signature=APO_CONNECTION_PROPERTY_SIGNATURE;
        APO_CONNECTION_PROPERTY *ip=&src,*op=&dst;
        rt->APOProcess(1,&ip,1,&op);
        if(dst.u32BufferFlags!=BUFFER_VALID || dst.u32ValidFrameCount!=frames)throw E_FAIL;
        if(bypass && memcmp(in.data(),out.data(),in.size()*sizeof(float)))throw E_FAIL;
        if(block>=40)for(size_t i=0;i<in.size();i++){pin+=in[i]*in[i];pout+=out[i]*out[i];}
    }
    if(perf && (variant==LegacyEq || variant==LegacyBypass || variant==TenPeaks))
        benchmark(rt.Get(),frames,fmt.fFramesPerSecond,in,out,variant);
    check(config->UnlockForProcess());
    double db=10*log10(pout/pin);
    printf("250 Hz / %.0f Hz / %lu channels / %s = %.3f dB\n",fmt.fFramesPerSecond,fmt.dwSamplesPerFrame,bypass?"bypass":"EQ",db);
    if(!std::isfinite(db) || fabs(db-expectedDb)>0.02)throw E_FAIL;
}

// Memory-store-only host. No collection, live endpoint, activation or playback.
// Both the original and updated settings must be visible on ONE locked graph.
static void live_fixture(IClassFactory* factory, const GUID& classId){
    ComPtr<IPropertyStore> memory;
    check(PSCreateMemoryPropertyStore(IID_PPV_ARGS(&memory)));
    auto put=[&](const PROPERTYKEY& key, const wchar_t* text){
        PROPVARIANT v{};
        check(InitPropVariantFromString(text,&v));
        const HRESULT hr=memory->SetValue(key,v);
        PropVariantClear(&v);
        check(hr);
        check(memory->Commit());
    };
    const PROPERTYKEY parent={{0xb3f8fa53,0x0004,0x438e,{0x90,0x03,0x51,0xa4,0x6e,0x13,0x9b,0xfc}},2};
    const PROPERTYKEY instance={{0x9c119480,0xddc2,0x4954,{0xa1,0x50,0x5b,0xd2,0x40,0xd4,0x54,0xad}},2};
    const PROPERTYKEY eq={clsid,3};
    put(parent,LR"({1}.USB\VID_046D&PID_0B39&MI_00\isolated-fixture)");
    put(instance,LR"(SWD\MMDEVAPI\{0.0.0.00000000}.{CCE51093-305C-4A65-8FE9-6760301D3414})");
    auto level=[&](int db){
        std::wstring json=LR"({"version":1,"bands":[],"preamp":{"Manual":)";
        json+=std::to_wstring(db)+LR"(},"bypass":false})";
        put(eq,json.c_str());
    };
    level(-6);
    ComPtr<IAudioProcessingObject> effect;
    check(factory->CreateInstance(nullptr,IID_PPV_ARGS(&effect)));
    APO_REG_PROPERTIES* reg=nullptr;
    check(effect->GetRegistrationProperties(&reg));
    const bool classMatches=reg && IsEqualGUID(reg->clsid,classId);
    CoTaskMemFree(reg);
    if(!classMatches)throw E_UNEXPECTED;
    APOInitSystemEffects2 init{};
    init.APOInit={sizeof(init),classId};
    init.pAPOEndpointProperties=memory.Get();
    check(effect->Initialize(sizeof(init),reinterpret_cast<BYTE*>(&init)));
    ComPtr<IAudioProcessingObjectConfiguration> config;
    ComPtr<IAudioProcessingObjectRT> rt;
    check(effect.As(&config)); check(effect.As(&rt));
    auto media=Make<Format>();
    media->value.guidFormatType=KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
    media->value.dwSamplesPerFrame=2;
    media->value.fFramesPerSecond=48000;
    media->value.dwBytesPerSampleContainer=4;
    media->value.dwValidBitsPerSample=32;
    constexpr unsigned frames=128;
    APO_CONNECTION_DESCRIPTOR desc{};
    desc.pFormat=media.Get(); desc.u32MaxFrameCount=frames;
    desc.u32Signature=APO_CONNECTION_DESCRIPTOR_SIGNATURE;
    APO_CONNECTION_DESCRIPTOR* descriptors[]={&desc};
    check(config->LockForProcess(1,descriptors,1,descriptors));
    std::vector<float> input(frames*2,0.25f), output(input.size());
    APO_CONNECTION_PROPERTY src{},dst{};
    src.u32Signature=dst.u32Signature=APO_CONNECTION_PROPERTY_SIGNATURE;
    src.u32BufferFlags=BUFFER_VALID; src.u32ValidFrameCount=frames;
    src.pBuffer=reinterpret_cast<UINT_PTR>(input.data());
    dst.pBuffer=reinterpret_cast<UINT_PTR>(output.data());
    APO_CONNECTION_PROPERTY *ip=&src,*op=&dst;
    auto wait_for=[&](double db){
        const double expected=0.25*std::pow(10.,db/20.);
        const auto deadline=std::chrono::steady_clock::now()+std::chrono::seconds(3);
        do {
            rt->APOProcess(1,&ip,1,&op);
            if(dst.u32BufferFlags!=BUFFER_VALID || dst.u32ValidFrameCount!=frames)throw E_FAIL;
            bool ready=true;
            for(float sample:output){
                if(!std::isfinite(sample) || sample<0. || sample>0.25001)throw E_FAIL;
                if(std::abs(sample-expected)>0.00001)ready=false;
            }
            if(ready)return;
            Sleep(5);
        }while(std::chrono::steady_clock::now()<deadline);
        throw HRESULT_FROM_WIN32(ERROR_TIMEOUT);
    };
    wait_for(-6);
    level(-18); level(-12); wait_for(-12);
    put(eq,L"{"); wait_for(0);
    level(-9); wait_for(-9);
    // A different receiver instance must no longer influence this stream.
    put(parent,LR"({1}.USB\VID_046D&PID_0B39&MI_00\replacement)");
    level(-3); wait_for(0);
    check(config->UnlockForProcess());
    printf("Private PID 3 reload, recovery and endpoint isolation passed.\n");
}

int wmain(int argc,wchar_t**argv){
    if(argc<3)return 2;
    bool perf=false,win11=false;
    for(int i=3;i<argc;i++){
        if(wcscmp(argv[i],L"--benchmark")==0)perf=true;
        else if(wcscmp(argv[i],L"--win11")==0)win11=true;
        else return 2;
    }
    const GUID& classId=win11?clsid11:clsid;
    try{
        check(CoInitializeEx(nullptr,COINIT_MULTITHREADED));
        if(perf)memory("before_dll");
        auto dll=LoadLibraryW(argv[1]);
        if(!dll)throw HRESULT_FROM_WIN32(GetLastError());
        if(perf)memory("after_dll");
        auto get=reinterpret_cast<HRESULT(STDAPICALLTYPE*)(REFCLSID,REFIID,void**)>(GetProcAddress(dll,"DllGetClassObject"));
        if(!get)throw E_NOINTERFACE;
        ComPtr<IClassFactory> factory;
        check(get(classId,IID_PPV_ARGS(&factory)));
        if(wcscmp(argv[2],L"--private")==0){
            live_fixture(factory.Get(),classId);
            factory.Reset();
            auto canUnload=reinterpret_cast<HRESULT(STDAPICALLTYPE*)()>(GetProcAddress(dll,"DllCanUnloadNow"));
            if(!canUnload)throw E_NOINTERFACE;
            for(unsigned attempt=0;attempt<300 && canUnload()!=S_OK;attempt++)Sleep(10);
            if(canUnload()!=S_OK)throw E_FAIL;
            FreeLibrary(dll);
            CoUninitialize();
            return 0;
        }
        ComPtr<IMMDeviceEnumerator> enumerator;
        check(CoCreateInstance(__uuidof(MMDeviceEnumerator),nullptr,CLSCTX_ALL,IID_PPV_ARGS(&enumerator)));
        ComPtr<IMMDeviceCollection> devices;
        check(enumerator->EnumAudioEndpoints(eAll,DEVICE_STATE_ACTIVE,&devices));
        unsigned count=0,matched=0,rejected[2]={};
        check(devices->GetCount(&count));
        std::wstring expected=std::wstring(L"{0.0.0.00000000}.")+argv[2];
        for(unsigned i=0;i<count;i++){
            ComPtr<IMMDevice> device;
            check(devices->Item(i,&device));
            LPWSTR id=nullptr;check(device->GetId(&id));
            bool target=_wcsicmp(id,expected.c_str())==0;
            CoTaskMemFree(id);
            ComPtr<IPropertyStore> endpoint;
            check(device->OpenPropertyStore(STGM_READ,&endpoint));
            ComPtr<IMMEndpoint> endpointInfo; check(device.As(&endpointInfo));
            EDataFlow flow;check(endpointInfo->GetDataFlow(&flow));
            const unsigned variants=perf ? TenPeaks+1u : TenPeaks;
            for(unsigned variant=0;variant<variants;variant++){
                const bool bypass=variant==LegacyBypass || variant==StoredBypass ||
                                  variant==BrokenJson || variant==WrongType;
                ComPtr<IAudioProcessingObject> effect;
                check(factory->CreateInstance(nullptr,IID_PPV_ARGS(&effect)));
                ComPtr<IPropertyStore> props;
                check(PSCreateMemoryPropertyStore(IID_PPV_ARGS(&props)));
                PROPERTYKEY key={clsid,2}; PROPVARIANT value{};
                // PID 3 must win even when the legacy bypass disagrees.
                check(InitPropVariantFromUInt32(variant==LegacyBypass || variant==StoredEq,&value));
                check(props->SetValue(key,value));PropVariantClear(&value);
                APOInitSystemEffects2 init{};
                init.APOInit={sizeof(init),classId};
                init.pAPOEndpointProperties=endpoint.Get();
                init.pAPOSystemEffectsProperties=props.Get();
                // Copy the real device identity into a private property store for
                // GUI settings tests. The live device store stays read-only.
                ComPtr<IPropertyStore> overlay;
                if(target){
                    check(PSCreateMemoryPropertyStore(IID_PPV_ARGS(&overlay)));
                    const PROPERTYKEY ids[]={
                        {{0xb3f8fa53,0x0004,0x438e,{0x90,0x03,0x51,0xa4,0x6e,0x13,0x9b,0xfc}},2},
                        {{0x9c119480,0xddc2,0x4954,{0xa1,0x50,0x5b,0xd2,0x40,0xd4,0x54,0xad}},2}
                    };
                    for(auto id:ids){
                        PROPVARIANT v{};check(endpoint->GetValue(id,&v));
                        check(overlay->SetValue(id,v));PropVariantClear(&v);
                    }
                    if(variant!=LegacyEq && variant!=LegacyBypass){
                        std::wstring json=LR"({"version":1,"bands":[],"preamp":{"Manual":-12.0},"bypass":)";
                        json+=bypass?L"true}":L"false}";
                        if(variant==TenPeaks){
                            json=LR"({"version":1,"bands":[)";
                            for(int j=0;j<10;j++){
                                if(j)json+=L",";
                                json+=LR"({"kind":"Peak","enabled":true,"hz":250,"gain_db":-0.5,"q":1})";
                            }
                            json+=LR"(],"preamp":{"Manual":-1},"bypass":false})";
                        }else if(variant==BrokenJson){
                            json=L"{";
                        }
                        PROPVARIANT v{};
                        if(variant==WrongType)check(InitPropVariantFromUInt32(1,&v));
                        else check(InitPropVariantFromString(json.c_str(),&v));
                        PROPERTYKEY settingsKey={clsid,3};
                        check(overlay->SetValue(settingsKey,v));PropVariantClear(&v);
                    }
                    init.pAPOEndpointProperties=overlay.Get();
                }
                HRESULT hr=effect->Initialize(sizeof(init),reinterpret_cast<BYTE*>(&init));
                if(target){
                    check(hr);
                    const double db=bypass ? 0. : (variant==StoredEq ? -12. : (variant==TenPeaks ? -6. : -8.583));
                    measure(effect.Get(),device.Get(),bypass,db,perf,variant);
                }
                else if(SUCCEEDED(hr))throw E_UNEXPECTED;
            }
            if(target)matched++;else rejected[flow]++;
        }
        printf("accepted %u; excluded render %u / capture %u\n",matched,rejected[eRender],rejected[eCapture]);
        return matched==1 && rejected[eRender] && rejected[eCapture]?0:1;
    }catch(HRESULT hr){fprintf(stderr,"COM test failed: 0x%08lx\n",static_cast<unsigned long>(hr));return 1;}
}


