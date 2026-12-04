package parse

import (
	"encoding/json"
	"fmt"
	"slices"
	"strings"
	"testing"
)

func TestDecodeSubtitleFormats(t *testing.T) {
	data := []byte(`{"automatic_captions":{
		"de":[],
		"en":[{"url":"https://example.test/en.vtt","name":"English"},{"url":"ignored","name":"ignored"}],
		"fr":{"url":"https://example.test/fr.vtt"},
		"it":[{"name":false,"url":"https://example.test/it.vtt"}],
		"ja":[null,{"url":"ignored"}],
		"ko":42,
		"live_chat":[{"url":"ignored"}],
		"zh":null
	}}`)
	var raw rawInfo
	if err := json.Unmarshal(data, &raw); err != nil {
		t.Fatal(err)
	}
	got := buildSubtitles(raw.AutomaticCaptions)
	want := []Subtitle{
		{Language: "de", Name: "de"},
		{Language: "en", Name: "English", URL: "https://example.test/en.vtt"},
		{Language: "fr", Name: "fr", URL: "https://example.test/fr.vtt"},
		{Language: "it", Name: "it", URL: "https://example.test/it.vtt"},
		{Language: "ja", Name: "ja"},
		{Language: "ko", Name: "ko"},
		{Language: "zh", Name: "zh"},
	}
	if !slices.Equal(got, want) {
		t.Fatalf("解码结果为 %+v，期望 %+v", got, want)
	}
}

func BenchmarkDecodeAutomaticCaptions(b *testing.B) {
	var fixture strings.Builder
	fixture.WriteString(`{"automatic_captions":{`)
	entry := `{"url":"https://example.test/sub?` + strings.Repeat("x", 1200) + `","name":"字幕","ext":"vtt"}`
	for i := range 120 {
		if i > 0 {
			fixture.WriteByte(',')
		}
		fmt.Fprintf(&fixture, `"lang-%03d":[%s%s]`, i, entry, strings.Repeat(","+entry, 7))
	}
	fixture.WriteString("}}")
	data := []byte(fixture.String())
	b.ReportAllocs()
	b.ResetTimer()
	for range b.N {
		var raw rawInfo
		if err := json.Unmarshal(data, &raw); err != nil {
			b.Fatal(err)
		}
		if got := buildSubtitles(raw.AutomaticCaptions); len(got) != 120 {
			b.Fatalf("字幕语言数为 %d，期望 120", len(got))
		}
	}
}
