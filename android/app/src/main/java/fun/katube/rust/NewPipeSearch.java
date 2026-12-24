package fun.katube.rust;

import org.json.JSONArray;
import org.json.JSONObject;
import org.schabi.newpipe.extractor.Image;
import org.schabi.newpipe.extractor.InfoItem;
import org.schabi.newpipe.extractor.ListExtractor;
import org.schabi.newpipe.extractor.NewPipe;
import org.schabi.newpipe.extractor.ServiceList;
import org.schabi.newpipe.extractor.localization.ContentCountry;
import org.schabi.newpipe.extractor.localization.Localization;
import org.schabi.newpipe.extractor.search.SearchExtractor;
import org.schabi.newpipe.extractor.services.youtube.linkHandler.YoutubeSearchQueryHandlerFactory;
import org.schabi.newpipe.extractor.stream.StreamInfoItem;

import java.util.Collections;
import java.util.List;
import java.util.Locale;

public final class NewPipeSearch {
    private static final int MAX_RESULTS = 20;
    private static boolean initialized = false;

    private NewPipeSearch() {}

    public static synchronized void init() {
        if (initialized) {
            return;
        }
        NewPipe.init(
                new HttpUrlDownloader(),
                new Localization("id", "ID"),
                new ContentCountry("ID")
        );
        initialized = true;
    }

    public static String searchJson(String query) {
        JSONObject root = new JSONObject();
        try {
            init();
            SearchExtractor extractor = ServiceList.YouTube.getSearchExtractor(
                    query,
                    Collections.singletonList(YoutubeSearchQueryHandlerFactory.VIDEOS),
                    ""
            );
            extractor.fetchPage();
            ListExtractor.InfoItemsPage<InfoItem> page = extractor.getInitialPage();
            JSONArray arr = new JSONArray();

            for (InfoItem raw : page.getItems()) {
                if (!(raw instanceof StreamInfoItem)) {
                    continue;
                }
                StreamInfoItem item = (StreamInfoItem) raw;
                String id = extractVideoId(item.getUrl());
                if (id == null || id.isEmpty()) {
                    continue;
                }

                String thumb = pickThumbnail(item.getThumbnails(), id);
                long dur = item.getDuration();

                JSONObject obj = new JSONObject();
                obj.put("id", id);
                obj.put("title", item.getName() != null ? item.getName() : ("YouTube (" + id + ")"));
                obj.put("channel", item.getUploaderName() != null ? item.getUploaderName() : "YouTube");
                obj.put("thumbnail", thumb);
                if (dur > 0) {
                    obj.put("duration", formatDuration(dur));
                } else {
                    obj.put("duration", JSONObject.NULL);
                }
                obj.put("source", "newpipe-extractor");
                arr.put(obj);

                if (arr.length() >= MAX_RESULTS) {
                    break;
                }
            }

            root.put("ok", true);
            root.put("items", arr);
        } catch (Throwable t) {
            try {
                root.put("ok", false);
                root.put("error", t.getMessage() != null ? t.getMessage() : t.getClass().getSimpleName());
            } catch (Exception ignored) {
                return "{\"ok\":false,\"error\":\"Search failed\"}";
            }
        }
        return root.toString();
    }

    private static String pickThumbnail(List<Image> images, String videoId) {
        if (images != null && !images.isEmpty()) {
            Image best = images.get(0);
            for (Image img : images) {
                if (img.getUrl().contains("hqdefault") || img.getWidth() >= 320 && img.getWidth() <= 640) {
                    best = img;
                    break;
                }
            }
            if (best != null && !best.getUrl().isEmpty()) {
                return best.getUrl();
            }
        }
        return "https://i.ytimg.com/vi/" + videoId + "/hqdefault.jpg";
    }

    private static String extractVideoId(String url) {
        if (url == null || url.isEmpty()) {
            return null;
        }
        int vIdx = url.indexOf("v=");
        if (vIdx >= 0) {
            return takeId(url.substring(vIdx + 2));
        }
        int shortIdx = url.indexOf("youtu.be/");
        if (shortIdx >= 0) {
            return takeId(url.substring(shortIdx + "youtu.be/".length()));
        }
        int shortsIdx = url.indexOf("/shorts/");
        if (shortsIdx >= 0) {
            return takeId(url.substring(shortsIdx + "/shorts/".length()));
        }
        int embedIdx = url.indexOf("/embed/");
        if (embedIdx >= 0) {
            return takeId(url.substring(embedIdx + "/embed/".length()));
        }
        return null;
    }

    private static String takeId(String rest) {
        StringBuilder sb = new StringBuilder(11);
        for (int i = 0; i < rest.length() && sb.length() < 11; i++) {
            char c = rest.charAt(i);
            if ((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z')
                    || (c >= '0' && c <= '9') || c == '_' || c == '-') {
                sb.append(c);
            } else {
                break;
            }
        }
        return sb.length() == 11 ? sb.toString() : null;
    }

    private static String formatDuration(long seconds) {
        long h = seconds / 3600;
        long m = (seconds % 3600) / 60;
        long s = seconds % 60;
        if (h > 0) {
            return String.format(Locale.US, "%d:%02d:%02d", h, m, s);
        }
        return String.format(Locale.US, "%d:%02d", m, s);
    }
}
