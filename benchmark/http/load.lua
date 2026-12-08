function init(args)
    if args[1] == "echo" then
        wrk.method = "POST"
        wrk.body = string.rep("x", 1024)
        wrk.headers["Content-Type"] = "application/octet-stream"
    end
end

function done(summary, latency, requests)
    local e = summary.errors
    io.write(string.format(
        'HTTP_BENCH_JSON {"requests":%d,"duration_us":%d,"bytes":%d,' ..
        '"latency_mean_us":%.3f,"p50_us":%.3f,"p80_us":%.3f,"p90_us":%.3f,' ..
        '"p99_us":%.3f,"p999_us":%.3f,"max_us":%.3f,' ..
        '"errors":{"connect":%d,"read":%d,"write":%d,"status":%d,"timeout":%d}}\n',
        summary.requests, summary.duration, summary.bytes, latency.mean,
        latency:percentile(50), latency:percentile(80), latency:percentile(90), latency:percentile(99),
        latency:percentile(99.9), latency.max,
        e.connect, e.read, e.write, e.status, e.timeout
    ))
end
