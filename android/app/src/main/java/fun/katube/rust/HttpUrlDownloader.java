package fun.katube.rust;

import org.schabi.newpipe.extractor.downloader.Downloader;
import org.schabi.newpipe.extractor.downloader.Request;
import org.schabi.newpipe.extractor.downloader.Response;
import org.schabi.newpipe.extractor.exceptions.ReCaptchaException;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.util.List;
import java.util.Map;
import java.util.zip.GZIPInputStream;

public final class HttpUrlDownloader extends Downloader {
    private static final String DEFAULT_USER_AGENT =
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:128.0) Gecko/20100101 Firefox/128.0";
    private static final int CONNECT_TIMEOUT_MS = 12_000;
    private static final int READ_TIMEOUT_MS = 15_000;

    @Override
    public Response execute(final Request request) throws IOException, ReCaptchaException {
        HttpURLConnection conn = null;
        try {
            URL url = new URL(request.url());
            conn = (HttpURLConnection) url.openConnection();
            conn.setRequestMethod(request.httpMethod());
            conn.setConnectTimeout(CONNECT_TIMEOUT_MS);
            conn.setReadTimeout(READ_TIMEOUT_MS);
            conn.setInstanceFollowRedirects(true);

            boolean hasUserAgent = false;
            boolean hasAcceptEncoding = false;
            for (Map.Entry<String, List<String>> entry : request.headers().entrySet()) {
                String key = entry.getKey();
                if (key == null) continue;
                if (key.equalsIgnoreCase("User-Agent")) hasUserAgent = true;
                if (key.equalsIgnoreCase("Accept-Encoding")) hasAcceptEncoding = true;
                List<String> values = entry.getValue();
                if (values == null) continue;
                for (String value : values) {
                    if (value != null) {
                        conn.addRequestProperty(key, value);
                    }
                }
            }
            if (!hasUserAgent) {
                conn.setRequestProperty("User-Agent", DEFAULT_USER_AGENT);
            }
            if (!hasAcceptEncoding) {
                conn.setRequestProperty("Accept-Encoding", "gzip");
            }

            byte[] dataToSend = request.dataToSend();
            if (dataToSend != null && dataToSend.length > 0) {
                conn.setDoOutput(true);
                conn.setFixedLengthStreamingMode(dataToSend.length);
                try (OutputStream out = conn.getOutputStream()) {
                    out.write(dataToSend);
                }
            }

            int statusCode = conn.getResponseCode();
            String statusMessage = conn.getResponseMessage();
            if (statusMessage == null) statusMessage = "";

            if (statusCode == 429) {
                throw new ReCaptchaException("reCaptcha Challenge requested", request.url());
            }

            InputStream rawStream = statusCode >= 400 ? conn.getErrorStream() : conn.getInputStream();
            String body = "";
            if (rawStream != null) {
                String contentEncoding = conn.getContentEncoding();
                InputStream decoded = (contentEncoding != null
                        && contentEncoding.toLowerCase().contains("gzip"))
                        ? new GZIPInputStream(rawStream)
                        : rawStream;
                body = readAllUtf8(decoded);
            }

            String latestUrl = conn.getURL() != null ? conn.getURL().toString() : request.url();
            return new Response(statusCode, statusMessage, conn.getHeaderFields(), body, latestUrl);
        } finally {
            if (conn != null) {
                conn.disconnect();
            }
        }
    }

    private static String readAllUtf8(InputStream stream) throws IOException {
        try (InputStream in = stream; ByteArrayOutputStream out = new ByteArrayOutputStream()) {
            byte[] buf = new byte[8192];
            int n;
            while ((n = in.read(buf)) != -1) {
                out.write(buf, 0, n);
            }
            return out.toString(StandardCharsets.UTF_8.name());
        }
    }
}
